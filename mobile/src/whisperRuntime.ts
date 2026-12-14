import * as LegacyFS from 'expo-file-system/legacy';
import { initWhisper, type WhisperContext } from 'whisper.rn';
import type { Media, Note } from './model';
import { decodeAudioToWav16k, execute, modelDirectory } from './native';
import { cleanWhisperTranscript } from './text';
import { formatTimestampTag, localYmd } from './transcript';

const WHISPER_FILENAME = 'ggml-small-q5_1.bin';
const WHISPER_URL = 'https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin';
const MIN_WHISPER_BYTES = 80 * 1024 * 1024;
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
let modelPromise: Promise<string> | null = null;

const statusListeners = new Set<StatusListener>();
const transcriptListeners = new Set<TranscriptListener>();
const progressListeners = new Set<ProgressListener>();

type DictateJob = {
  kind: 'dictate';
  data: string;
  mime: string;
  language: 'pl' | 'en';
  resolve: (text: string) => void;
  reject: (err: Error) => void;
};
type NoteJob = {
  kind: 'note';
  noteId: string;
  mediaId: string;
  data: string;
  mime: string;
  recordedAt?: number;
  language: 'pl' | 'en';
  urgent: boolean;
};

const dictateQueue: DictateJob[] = [];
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
  const dirUri = toFileUri(`${base}/whisper`);
  await LegacyFS.makeDirectoryAsync(dirUri, { intermediates: true }).catch(() => {});
  return `${base}/whisper/${WHISPER_FILENAME}`;
}

export async function isWhisperInstalled(): Promise<boolean> {
  try {
    const path = await whisperModelPath();
    const info = await LegacyFS.getInfoAsync(toFileUri(path));
    return info.exists && !info.isDirectory && (info.size ?? 0) >= MIN_WHISPER_BYTES;
  } catch {
    return false;
  }
}

async function ensureWhisperModel(en: boolean): Promise<string> {
  if (modelPromise) return modelPromise;
  modelPromise = (async () => {
    const path = await whisperModelPath();
    const uri = toFileUri(path);
    const info = await LegacyFS.getInfoAsync(uri);
    if (info.exists && !info.isDirectory && (info.size ?? 0) >= MIN_WHISPER_BYTES) {
      return path;
    }
    const partUri = `${uri}.part`;
    let lastPct = -1;
    const download = LegacyFS.createDownloadResumable(
      WHISPER_URL,
      partUri,
      {},
      prog => {
        const total = prog.totalBytesExpectedToWrite || 190 * 1024 * 1024;
        const pct = Math.min(99, Math.round((prog.totalBytesWritten / total) * 100));
        if (pct !== lastPct) {
          lastPct = pct;
          const mbDone = Math.round(prog.totalBytesWritten / (1024 * 1024));
          const mbTot = Math.round(total / (1024 * 1024));
          emitStatus({
            kind: 'downloading',
            progress: pct,
            detail: en ? `Downloading Whisper Small · ${mbDone}/${mbTot} MB` : `Pobieranie Whisper Small · ${mbDone}/${mbTot} MB`,
          });
        }
      },
    );
    const result = await download.downloadAsync();
    if (!result || (result.status !== 200 && result.status !== 206)) {
      throw new Error(en ? 'Could not download Whisper Small model.' : 'Nie udało się pobrać modelu Whisper Small.');
    }
    await LegacyFS.deleteAsync(uri, { idempotent: true }).catch(() => {});
    await LegacyFS.moveAsync({ from: partUri, to: uri });
    const verified = await LegacyFS.getInfoAsync(uri);
    if (!verified.exists || (verified.size ?? 0) < MIN_WHISPER_BYTES) {
      throw new Error(en ? 'Downloaded Whisper model is incomplete.' : 'Pobrany model Whisper jest niekompletny.');
    }
    return path;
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
  const current = ctx;
  ctx = null;
  if (current) {
    await current.release().catch(() => {});
  }
}

async function ensureContext(en: boolean): Promise<WhisperContext> {
  if (ctx) {
    scheduleIdleRelease();
    return ctx;
  }
  const path = await ensureWhisperModel(en);
  ctx = await initWhisper({ filePath: path });
  scheduleIdleRelease();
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
  timestamped: boolean,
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
        onProgress?.(overall, lines.join(timestamped ? '\n' : ' '));
      },
    });
    const res = await promise;
    const cleaned = cleanWhisperTranscript(res.result ?? '');
    if (cleaned) {
      if (timestamped) {
        const tag = formatTimestampTag(Math.floor(offset / 1000), useHours);
        lines.push(`${tag} ${cleaned}`);
      } else {
        lines.push(cleaned);
      }
    }
    const donePct = Math.min(99, Math.round(((i + 1) / totalChunks) * 100));
    onProgress?.(donePct, lines.join(timestamped ? '\n' : ' '));
  }
  return {
    text: lines.join(timestamped ? '\n' : ' ').trim(),
    durationSecs,
  };
}

async function drainQueue() {
  if (busy) return;
  const job: DictateJob | NoteJob | undefined = dictateQueue.shift() ?? urgentQueue.shift() ?? lazyQueue.shift();
  if (!job) return;
  busy = true;
  const en = job.language === 'en';
  let wavPath: string | null = null;
  try {
    const context = await ensureContext(en);
    if (job.kind === 'dictate') {
      emitStatus({
        kind: 'transcribing',
        detail: en ? 'Transcribing dictation…' : 'Transkrypcja dyktowania…',
      });
      wavPath = await decodeAudioToWav16k(job.data, job.mime);
      const { text } = await transcribeWavChunked(context, wavPath, job.language, false);
      let tagged = text;
      if (text.trim()) {
        try {
          const parsed = await execute({
            op: 'parseDates',
            text,
            anchorDate: localYmd(),
            isLong: false,
          });
          if (typeof parsed?.text === 'string' && parsed.text.trim()) {
            tagged = parsed.text.trim();
          }
        } catch {
          // Keep raw text if parseDates fails
        }
      }
      emitStatus({ kind: 'idle' });
      scheduleIdleRelease();
      job.resolve(tagged);
    } else {
      const key = `${job.noteId}:${job.mediaId}`;
      try {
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
          true,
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
        scheduleIdleRelease();
      } finally {
        queuedKeys.delete(key);
      }
    }
  } catch (err) {
    const error = err instanceof Error ? err : new Error(String(err));
    if (job.kind === 'dictate') {
      emitStatus({ kind: 'error', message: error.message });
      job.reject(error);
    } else {
      queuedKeys.delete(`${job.noteId}:${job.mediaId}`);
      if (job.urgent) {
        emitStatus({ kind: 'error', message: error.message });
      } else {
        emitStatus({ kind: 'idle' });
      }
    }
  } finally {
    if (wavPath) {
      void LegacyFS.deleteAsync(toFileUri(wavPath), { idempotent: true }).catch(() => {});
    }
    busy = false;
    void drainQueue();
  }
}

export function transcribeDictation(base64Audio: string, mime: string, language: 'pl' | 'en'): Promise<string> {
  return new Promise((resolve, reject) => {
    dictateQueue.push({ kind: 'dictate', data: base64Audio, mime, language, resolve, reject });
    void drainQueue();
  });
}

export function requestNoteTranscription(noteId: string, block: Media, language: 'pl' | 'en', urgent = true) {
  const file = block.files[0];
  if (!file || block.kind !== 'audio') return;
  const key = `${noteId}:${block.id}`;
  if (urgent) {
    const idx = lazyQueue.findIndex(j => j.noteId === noteId && j.mediaId === block.id);
    if (idx !== -1) lazyQueue.splice(idx, 1);
    if (!urgentQueue.some(j => j.noteId === noteId && j.mediaId === block.id)) {
      queuedKeys.add(key);
      urgentQueue.push({
        kind: 'note',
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
      kind: 'note',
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
