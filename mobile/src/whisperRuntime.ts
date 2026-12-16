import * as LegacyFS from 'expo-file-system/legacy';
import { initWhisper, type WhisperContext } from 'whisper.rn';
import type { Media, Note } from './model';
import { decodeAudioToWav16k, execute, modelDirectory } from './native';
import { cleanWhisperTranscript } from './text';
import { formatTimestampTag, localYmd } from './transcript';

const WHISPER_FILENAME = 'ggml-small-q5_1.bin';
const WHISPER_URL = `https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/${WHISPER_FILENAME}`;
const WHISPER_BYTES = 190_085_487;
const IDLE_RELEASE_MS = 120_000;
const CHUNK_MS = 60_000;
const SHORT_LIMIT_SECS = 45;

export type WhisperStatus =
  | { kind: 'idle' }
  | { kind: 'downloading'; progress: number; detail: string }
  | { kind: 'transcribing'; progress?: number; detail: string }
  | { kind: 'error'; message: string };

type StatusListener = (status: WhisperStatus) => void;
type TranscriptListener = (noteId: string, mediaId: string, transcript: string) => void;
type ProgressListener = (noteId: string, mediaId: string, progress: number, partialTranscript: string) => void;

let ctx: WhisperContext | null = null;
let idleTimer: ReturnType<typeof setTimeout> | null = null;
let status: WhisperStatus = { kind: 'idle' };
let busy = false;
let releaseRequested = false;
let modelPromise: Promise<string> | null = null;

const statusListeners = new Set<StatusListener>();
const transcriptListeners = new Set<TranscriptListener>();
const progressListeners = new Set<ProgressListener>();

type NoteJob = {
  noteId: string;
  mediaId: string;
  data: string;
  mime: string;
  recordedAt?: number;
  language: 'pl' | 'en';
  urgent: boolean;
};

const urgentQueue: NoteJob[] = [];
const lazyQueue: NoteJob[] = [];
const queuedKeys = new Set<string>();

function emitStatus(next: WhisperStatus) {
  status = next;
  statusListeners.forEach(fn => fn(next));
}

export function onWhisperStatus(fn: StatusListener) {
  statusListeners.add(fn);
  fn(status);
  return () => { statusListeners.delete(fn); };
}

export function onWhisperTranscript(fn: TranscriptListener) {
  transcriptListeners.add(fn);
  return () => { transcriptListeners.delete(fn); };
}

export function onWhisperProgress(fn: ProgressListener) {
  progressListeners.add(fn);
  return () => { progressListeners.delete(fn); };
}

function toFileUri(path: string) {
  return path.startsWith('file://') ? path : `file://${path}`;
}

async function whisperModelPath(): Promise<string> {
  const base = await modelDirectory();
  return `${base}/whisper/${WHISPER_FILENAME}`;
}

async function hasCompleteModel(uri: string) {
  const info = await LegacyFS.getInfoAsync(uri);
  return info.exists && !info.isDirectory && info.size === WHISPER_BYTES;
}

export async function isWhisperInstalled(): Promise<boolean> {
  try {
    return await hasCompleteModel(toFileUri(await whisperModelPath()));
  } catch {
    return false;
  }
}

async function ensureWhisperModel(en: boolean): Promise<string> {
  if (modelPromise) return modelPromise;
  modelPromise = (async () => {
    const path = await whisperModelPath();
    const uri = toFileUri(path);
    if (await hasCompleteModel(uri)) return path;
    await LegacyFS.makeDirectoryAsync(uri.slice(0, uri.lastIndexOf('/')), { intermediates: true });
    const partUri = `${uri}.part`;
    let lastPct = 0;
    const reportDownload = (pct: number, done: number) => {
      const mbDone = Math.round(done / (1024 * 1024));
      const mbTotal = Math.round(WHISPER_BYTES / (1024 * 1024));
      emitStatus({
        kind: 'downloading',
        progress: pct,
        detail: en ? `Downloading Whisper Small · ${mbDone}/${mbTotal} MB` : `Pobieranie Whisper Small · ${mbDone}/${mbTotal} MB`,
      });
    };
    reportDownload(0, 0);
    const download = LegacyFS.createDownloadResumable(
      WHISPER_URL,
      partUri,
      {},
      prog => {
        const pct = Math.min(99, Math.round((prog.totalBytesWritten / WHISPER_BYTES) * 100));
        if (pct !== lastPct) {
          lastPct = pct;
          reportDownload(pct, prog.totalBytesWritten);
        }
      },
    );
    try {
      const result = await download.downloadAsync();
      if (result?.status !== 200 || !(await hasCompleteModel(partUri))) {
        throw new Error(en ? 'Could not download the full Whisper model.' : 'Nie udało się pobrać pełnego modelu Whisper.');
      }
      await LegacyFS.moveAsync({ from: partUri, to: uri });
      return path;
    } finally {
      await LegacyFS.deleteAsync(partUri, { idempotent: true }).catch(() => {});
    }
  })().finally(() => {
    modelPromise = null;
  });
  return modelPromise;
}

function scheduleIdleRelease() {
  if (idleTimer) clearTimeout(idleTimer);
  idleTimer = setTimeout(() => {
    void releaseWhisper();
  }, IDLE_RELEASE_MS);
}

export async function releaseWhisper() {
  if (idleTimer) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
  if (busy) {
    releaseRequested = true;
    return;
  }
  const current = ctx;
  ctx = null;
  if (current) {
    await current.release().catch(() => {});
  }
}

async function ensureContext(en: boolean): Promise<WhisperContext> {
  if (!ctx) ctx = await initWhisper({ filePath: await ensureWhisperModel(en) });
  return ctx;
}

async function wavDurationSecs(wavPath: string): Promise<number> {
  try {
    const info = await LegacyFS.getInfoAsync(toFileUri(wavPath));
    if (info.exists && !info.isDirectory && typeof info.size === 'number' && info.size > 44) {
      return Math.max(1, Math.round((info.size - 44) / 32000));
    }
  } catch {
    // Fallback to single-pass transcription
  }
  return 0;
}

async function transcribeWavChunked(
  context: WhisperContext,
  wavPath: string,
  language: 'pl' | 'en',
  onProgress?: (pct: number, partial: string) => void,
): Promise<{ text: string; durationSecs: number }> {
  const durationSecs = await wavDurationSecs(wavPath);
  if (durationSecs <= SHORT_LIMIT_SECS) {
    const { promise } = context.transcribe(wavPath, {
      language,
      maxThreads: 4,
    });
    const res = await promise;
    return { text: cleanWhisperTranscript(res.result ?? ''), durationSecs };
  }

  const totalMs = durationSecs * 1000;
  const totalChunks = Math.ceil(totalMs / CHUNK_MS);
  const useHours = durationSecs >= 3600;
  const lines: string[] = [];

  for (let i = 0; i < totalChunks; i++) {
    const offset = i * CHUNK_MS;
    const duration = Math.min(CHUNK_MS, totalMs - offset);
    const { promise } = context.transcribe(wavPath, {
      language,
      maxThreads: 4,
      offset,
      duration,
      onProgress: chunkPct => {
        const overall = Math.min(99, Math.round(((i + chunkPct / 100) / totalChunks) * 100));
        onProgress?.(overall, lines.join('\n'));
      },
    });
    const res = await promise;
    const cleaned = cleanWhisperTranscript(res.result ?? '');
    if (cleaned) {
      const tag = formatTimestampTag(Math.floor(offset / 1000), useHours);
      lines.push(`${tag} ${cleaned}`);
    }
    const donePct = Math.min(99, Math.round(((i + 1) / totalChunks) * 100));
    onProgress?.(donePct, lines.join('\n'));
  }
  return {
    text: lines.join('\n').trim(),
    durationSecs,
  };
}

async function drainQueue() {
  if (busy) return;
  const job = urgentQueue.shift() ?? lazyQueue.shift();
  if (!job) return;
  if (idleTimer) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
  busy = true;
  const en = job.language === 'en';
  let wavPath: string | null = null;
  try {
    const context = await ensureContext(en);
    if (job.urgent) {
      emitStatus({
        kind: 'transcribing',
        progress: 0,
        detail: en ? 'Transcribing voice note…' : 'Transkrypcja głosówki…',
      });
    }
    wavPath = await decodeAudioToWav16k(job.data, job.mime);
    const { text: rawTranscript, durationSecs } = await transcribeWavChunked(
      context,
      wavPath,
      job.language,
      (pct, partial) => {
        if (job.urgent) {
          emitStatus({
            kind: 'transcribing',
            progress: pct,
            detail: en ? `Transcribing · ${pct}%` : `Transkrypcja · ${pct}%`,
          });
        }
        progressListeners.forEach(fn => fn(job.noteId, job.mediaId, pct, partial));
      },
    );
    if (!rawTranscript) {
      throw new Error(en ? 'No speech detected in this recording.' : 'Nie rozpoznano mowy w tym nagraniu.');
    }
    const snap = await execute({
      op: 'setTranscript',
      noteId: job.noteId,
      mediaId: job.mediaId,
      transcript: rawTranscript,
      ...(durationSecs > 0 ? { durationSecs } : {}),
      anchorDate: localYmd(job.recordedAt),
    });
    const savedNote = snap?.notes?.find?.((n: Note) => n.id === job.noteId);
    const savedMedia = savedNote?.media?.find?.((m: Media) => m.id === job.mediaId);
    const finalTranscript = typeof savedMedia?.transcript === 'string' ? savedMedia.transcript : rawTranscript;
    transcriptListeners.forEach(fn => fn(job.noteId, job.mediaId, finalTranscript));
    emitStatus({ kind: 'idle' });
  } catch (err) {
    const error = err instanceof Error ? err : new Error(String(err));
    if (job.urgent) {
      emitStatus({ kind: 'error', message: error.message });
    } else {
      emitStatus({ kind: 'idle' });
    }
  } finally {
    queuedKeys.delete(`${job.noteId}:${job.mediaId}`);
    if (wavPath) {
      void LegacyFS.deleteAsync(toFileUri(wavPath), { idempotent: true }).catch(() => {});
    }
    if (releaseRequested) {
      releaseRequested = false;
      const current = ctx;
      ctx = null;
      if (current) await current.release().catch(() => {});
    } else if (ctx) {
      scheduleIdleRelease();
    }
    busy = false;
    void drainQueue();
  }
}

export function requestNoteTranscription(noteId: string, block: Media, language: 'pl' | 'en', urgent = true) {
  const file = block.files[0];
  if (!file || block.kind !== 'audio') return;
  const key = `${noteId}:${block.id}`;
  if (urgent) {
    const idx = lazyQueue.findIndex(j => j.noteId === noteId && j.mediaId === block.id);
    if (idx !== -1) {
      const [job] = lazyQueue.splice(idx, 1);
      urgentQueue.push({ ...job, urgent: true });
    } else if (!queuedKeys.has(key)) {
      queuedKeys.add(key);
      urgentQueue.push({
        noteId,
        mediaId: block.id,
        data: file.data,
        mime: file.mime,
        recordedAt: block.recordedAt,
        language,
        urgent: true,
      });
    }
  } else if (!queuedKeys.has(key)) {
    queuedKeys.add(key);
    lazyQueue.push({
      noteId,
      mediaId: block.id,
      data: file.data,
      mime: file.mime,
      recordedAt: block.recordedAt,
      language,
      urgent: false,
    });
  }
  void drainQueue();
}

export async function enqueueLazyVoiceNotes(notes: Note[], writableBookIds: Set<string>, language: 'pl' | 'en') {
  if (!(await isWhisperInstalled())) return;
  for (const note of notes) {
    if (!writableBookIds.has(note.bookId)) continue;
    for (const block of note.media) {
      if (block.kind === 'audio' && !block.transcript?.trim() && block.files[0]) {
        requestNoteTranscription(note.id, block, language, false);
      }
    }
  }
}
