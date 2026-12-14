import { createAudioPlayer, setAudioModeAsync, type AudioPlayer } from 'expo-audio';
import * as LegacyFS from 'expo-file-system/legacy';
import { extractArchive } from 'react-native-sherpa-onnx/extraction';
import { createTTS, saveAudioToFile, type TtsEngine } from 'react-native-sherpa-onnx/tts';
import { cleanForSpeech, computeEnvelope, splitSpeechChunks } from './aiHelpers';
import { modelDirectory } from './native';

export { cleanForSpeech, computeEnvelope, splitSpeechChunks };

type VoiceConfig = {
  id: string;
  folder: string;
  url: string;
  approxMb: number;
};

const VOICES: Record<'pl' | 'en', VoiceConfig> = {
  pl: {
    id: 'pl_PL-gosia-medium',
    folder: 'vits-piper-pl_PL-gosia-medium',
    url: 'https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-pl_PL-gosia-medium.tar.bz2',
    approxMb: 63,
  },
  en: {
    id: 'en_US-lessac-medium',
    folder: 'vits-piper-en_US-lessac-medium',
    url: 'https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-en_US-lessac-medium.tar.bz2',
    approxMb: 63,
  },
};

export type PiperStatus =
  | { kind: 'idle' }
  | { kind: 'downloading'; progress: number; detail: string }
  | { kind: 'synthesizing' }
  | { kind: 'speaking' }
  | { kind: 'error'; message: string };

let engine: TtsEngine | null = null;
let engineLang: 'pl' | 'en' | null = null;
let activePlayer: AudioPlayer | null = null;
let levelTimer: ReturnType<typeof setInterval> | null = null;
let activeEpoch = 0;
let idleTimer: ReturnType<typeof setTimeout> | null = null;

function toFileUri(path: string) {
  return path.startsWith('file://') ? path : `file://${path}`;
}

async function ensureVoiceModel(
  language: 'pl' | 'en',
  onStatus?: (s: PiperStatus) => void,
): Promise<string> {
  const spec = VOICES[language];
  const base = await modelDirectory();
  const piperRoot = `${base}/piper`;
  const voiceDir = `${piperRoot}/${spec.folder}`;
  const tokensUri = toFileUri(`${voiceDir}/tokens.txt`);
  const existing = await LegacyFS.getInfoAsync(tokensUri);
  if (existing.exists) {
    return voiceDir;
  }

  await LegacyFS.makeDirectoryAsync(toFileUri(piperRoot), { intermediates: true }).catch(() => {});
  const archivePath = `${piperRoot}/${spec.folder}.tar.bz2`;
  const archiveUri = toFileUri(archivePath);
  const partUri = `${archiveUri}.part`;
  const en = language === 'en';
  let lastPct = -1;

  const dl = LegacyFS.createDownloadResumable(
    spec.url,
    partUri,
    {},
    prog => {
      const total = prog.totalBytesExpectedToWrite || spec.approxMb * 1024 * 1024;
      const pct = Math.min(92, Math.round((prog.totalBytesWritten / total) * 92));
      if (pct !== lastPct) {
        lastPct = pct;
        const mbDone = Math.round(prog.totalBytesWritten / (1024 * 1024));
        const mbTot = Math.round(total / (1024 * 1024));
        onStatus?.({
          kind: 'downloading',
          progress: pct,
          detail: en ? `Downloading Piper voice · ${mbDone}/${mbTot} MB` : `Pobieranie głosu Piper · ${mbDone}/${mbTot} MB`,
        });
      }
    },
  );
  const res = await dl.downloadAsync();
  if (!res || (res.status !== 200 && res.status !== 206)) {
    throw new Error(en ? 'Could not download Piper voice.' : 'Nie udało się pobrać głosu Piper.');
  }
  await LegacyFS.deleteAsync(archiveUri, { idempotent: true }).catch(() => {});
  await LegacyFS.moveAsync({ from: partUri, to: archiveUri });

  onStatus?.({
    kind: 'downloading',
    progress: 95,
    detail: en ? 'Unpacking Piper voice…' : 'Rozpakowywanie głosu Piper…',
  });
  const extracted = await extractArchive(
    { modelId: spec.folder, archivePath, format: 'tar.bz2' },
    piperRoot,
    { force: true, showNotificationsEnabled: false },
  );
  await LegacyFS.deleteAsync(archiveUri, { idempotent: true }).catch(() => {});
  if (!extracted.success) {
    throw new Error(en ? 'Failed to unpack Piper voice model.' : 'Nie udało się rozpakować modelu głosu Piper.');
  }
  return voiceDir;
}

function scheduleIdleRelease() {
  if (idleTimer) clearTimeout(idleTimer);
  idleTimer = setTimeout(() => {
    void releasePiper();
  }, 180_000);
}

export async function releasePiper() {
  if (idleTimer) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
  stopPiperPlayback();
  const prev = engine;
  engine = null;
  engineLang = null;
  if (prev) {
    await prev.destroy().catch(() => {});
  }
}

async function ensureEngine(language: 'pl' | 'en', onStatus?: (s: PiperStatus) => void): Promise<TtsEngine> {
  if (engine && engineLang === language) {
    scheduleIdleRelease();
    return engine;
  }
  if (engine) {
    await engine.destroy().catch(() => {});
    engine = null;
    engineLang = null;
  }
  const dir = await ensureVoiceModel(language, onStatus);
  engine = await createTTS({
    modelPath: { type: 'file', path: dir },
    modelType: 'vits',
    numThreads: 2,
  });
  engineLang = language;
  scheduleIdleRelease();
  return engine;
}

export async function warmupPiper(language: 'pl' | 'en', onStatus?: (s: PiperStatus) => void) {
  try {
    await ensureEngine(language, onStatus);
    onStatus?.({ kind: 'idle' });
  } catch (err) {
    onStatus?.({ kind: 'error', message: err instanceof Error ? err.message : String(err) });
  }
}

export function stopPiperPlayback() {
  activeEpoch++;
  if (levelTimer) {
    clearInterval(levelTimer);
    levelTimer = null;
  }
  if (activePlayer) {
    try {
      activePlayer.pause();
      activePlayer.remove();
    } catch {
      // already released
    }
    activePlayer = null;
  }
}

async function playWavWithEnvelope(
  wavPath: string,
  envelope: number[],
  durationSecs: number,
  epoch: number,
  onLevel: (level: number) => void,
): Promise<void> {
  await setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(() => {});
  if (epoch !== activeEpoch) return;
  const player = createAudioPlayer({ uri: toFileUri(wavPath) });
  activePlayer = player;
  player.play();

  const startedAt = Date.now();
  const totalMs = Math.max(250, Math.round(durationSecs * 1000) + 120);

  await new Promise<void>(resolve => {
    levelTimer = setInterval(() => {
      if (epoch !== activeEpoch) {
        if (levelTimer) clearInterval(levelTimer);
        levelTimer = null;
        onLevel(0);
        resolve();
        return;
      }
      const elapsed = Date.now() - startedAt;
      const frac = Math.min(0.999, elapsed / Math.max(1, durationSecs * 1000));
      const idx = Math.floor(frac * envelope.length);
      onLevel(envelope[idx] ?? 0.12);
      if (elapsed >= totalMs) {
        if (levelTimer) clearInterval(levelTimer);
        levelTimer = null;
        onLevel(0);
        resolve();
      }
    }, 33);
  });

  if (activePlayer === player) {
    try { player.remove(); } catch { /* ignore */ }
    activePlayer = null;
  }
}

export async function speakWithPiper(
  text: string,
  language: 'pl' | 'en',
  callbacks: {
    onStatus?: (status: PiperStatus) => void;
    onLevel?: (level: number) => void;
  },
): Promise<void> {
  stopPiperPlayback();
  const epoch = activeEpoch;
  const chunks = splitSpeechChunks(text);
  if (!chunks.length) return;

  try {
    const tts = await ensureEngine(language, callbacks.onStatus);
    if (epoch !== activeEpoch) return;

    const cacheDir = `${LegacyFS.cacheDirectory ?? ''}notatnik-piper`;
    await LegacyFS.makeDirectoryAsync(cacheDir, { intermediates: true }).catch(() => {});

    for (let i = 0; i < chunks.length; i++) {
      if (epoch !== activeEpoch) break;
      callbacks.onStatus?.({ kind: 'synthesizing' });
      const audio = await tts.generateSpeech(chunks[i], { speed: 1.0 });
      if (epoch !== activeEpoch) break;
      const { envelope, durationSecs } = computeEnvelope(audio.samples, audio.sampleRate);
      const wavPath = `${cacheDir.replace(/^file:\/\//, '')}/tts-${epoch}-${i}.wav`;
      await saveAudioToFile(audio, wavPath);
      if (epoch !== activeEpoch) {
        void LegacyFS.deleteAsync(toFileUri(wavPath), { idempotent: true }).catch(() => {});
        break;
      }
      callbacks.onStatus?.({ kind: 'speaking' });
      await playWavWithEnvelope(wavPath, envelope, durationSecs, epoch, lvl => callbacks.onLevel?.(lvl));
      void LegacyFS.deleteAsync(toFileUri(wavPath), { idempotent: true }).catch(() => {});
    }
    if (epoch === activeEpoch) {
      callbacks.onLevel?.(0);
      callbacks.onStatus?.({ kind: 'idle' });
    }
  } catch (err) {
    if (epoch === activeEpoch) {
      callbacks.onLevel?.(0);
      callbacks.onStatus?.({
        kind: 'error',
        message: err instanceof Error ? err.message : String(err),
      });
    }
  }
}
