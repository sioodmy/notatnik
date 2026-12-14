import * as LegacyFS from 'expo-file-system/legacy';
import { initWhisper, type WhisperContext } from 'whisper.rn';
import { cleanWhisperTranscript } from './aiHelpers';
import type { Media, Note } from './model';
import { decodeAudioToWav16k, execute, modelDirectory } from './native';

export { cleanWhisperTranscript };

const WHISPER_FILENAME = 'ggml-small-q5_1.bin';
const WHISPER_URL = 'https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin';
const MIN_WHISPER_BYTES = 80 * 1024 * 1024;
const IDLE_RELEASE_MS = 120_000;

export type WhisperStatus =
  | { kind: 'idle' }
  | { kind: 'downloading'; progress: number; detail: string }
  | { kind: 'transcribing'; detail: string }
  | { kind: 'error'; message: string };

type StatusListener = (status: WhisperStatus) => void;
type TranscriptListener = (noteId: string, mediaId: string, transcript: string) => void;

let ctx: WhisperContext | null = null;
let idleTimer: ReturnType<typeof setTimeout> | null = null;
let status: WhisperStatus = { kind: 'idle' };
let busy = false;
let modelPromise: Promise<string> | null = null;

const statusListeners = new Set<StatusListener>();
const transcriptListeners = new Set<TranscriptListener>();

type NoteJob = { noteId: string; mediaId: string; data: string; mime: string; language: 'pl' | 'en'; urgent: boolean };
const urgentQueue: NoteJob[] = [];
const lazyQueue: NoteJob[] = [];
const queuedKeys = new Set<string>();

function emitStatus(next: WhisperStatus) {
  status = next;
  statusListeners.forEach(fn => fn(next));
}

export function getWhisperStatus() {
  return status;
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

/** Transcribe any local audio file (recording or decoded WAV) into text. */
export async function transcribeAudioFile(
  fileUriOrPath: string,
  mime: string,
  language: 'pl' | 'en',
): Promise<string> {
  const en = language === 'en';
  let wavPath: string | null = null;
  try {
    const context = await ensureContext(en);
    emitStatus({
      kind: 'transcribing',
      detail: en ? 'Transcribing speech…' : 'Rozpoznawanie mowy…',
    });
    let targetPath = fileUriOrPath.replace(/^file:\/\//, '');
    if (!targetPath.toLowerCase().endsWith('.wav')) {
      const b64 = await LegacyFS.readAsStringAsync(toFileUri(targetPath), {
        encoding: LegacyFS.EncodingType.Base64,
      });
      wavPath = await decodeAudioToWav16k(b64, mime);
      targetPath = wavPath;
    }
    const { promise } = context.transcribe(targetPath, {
      language,
      maxThreads: 4,
    });
    const res = await promise;
    const text = cleanWhisperTranscript(res.result ?? '');
    emitStatus({ kind: 'idle' });
    scheduleIdleRelease();
    return text;
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    emitStatus({ kind: 'error', message: msg });
    throw err;
  } finally {
    if (wavPath) {
      void LegacyFS.deleteAsync(toFileUri(wavPath), { idempotent: true }).catch(() => {});
    }
  }
}

async function drainQueue() {
  if (busy) return;
  const job = urgentQueue.shift() ?? lazyQueue.shift();
  if (!job) return;
  busy = true;
  const key = `${job.noteId}:${job.mediaId}`;
  const en = job.language === 'en';
  let wavPath: string | null = null;
  try {
    const context = await ensureContext(en);
    if (job.urgent) {
      emitStatus({
        kind: 'transcribing',
        detail: en ? 'Transcribing voice note…' : 'Transkrypcja głosówki…',
      });
    }
    wavPath = await decodeAudioToWav16k(job.data, job.mime);
    const { promise } = context.transcribe(wavPath, {
      language: job.language,
      maxThreads: 4,
    });
    const res = await promise;
    const transcript = cleanWhisperTranscript(res.result ?? '');
    await execute({
      op: 'setTranscript',
      noteId: job.noteId,
      mediaId: job.mediaId,
      transcript,
    });
    transcriptListeners.forEach(fn => fn(job.noteId, job.mediaId, transcript));
    emitStatus({ kind: 'idle' });
    scheduleIdleRelease();
  } catch (err) {
    if (job.urgent) {
      emitStatus({
        kind: 'error',
        message: err instanceof Error ? err.message : String(err),
      });
    } else {
      emitStatus({ kind: 'idle' });
    }
  } finally {
    queuedKeys.delete(key);
    if (wavPath) {
      void LegacyFS.deleteAsync(toFileUri(wavPath), { idempotent: true }).catch(() => {});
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
    if (idx !== -1) lazyQueue.splice(idx, 1);
    if (!urgentQueue.some(j => j.noteId === noteId && j.mediaId === block.id)) {
      queuedKeys.add(key);
      urgentQueue.push({ noteId, mediaId: block.id, data: file.data, mime: file.mime, language, urgent: true });
    }
  } else if (!queuedKeys.has(key)) {
    queuedKeys.add(key);
    lazyQueue.push({ noteId, mediaId: block.id, data: file.data, mime: file.mime, language, urgent: false });
  }
  void drainQueue();
}

export async function enqueueLazyVoiceNotes(notes: Note[], writableBookIds: Set<string>, language: 'pl' | 'en') {
  // Automatically run lazy background transcription once Whisper Small is cached on device.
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
