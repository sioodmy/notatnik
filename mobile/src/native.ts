import { requireNativeModule } from 'expo-modules-core';

export type RenderedPdfPage = {
  data: string;
  width: number;
  height: number;
  pageCount: number;
};

type NotatnikCore = {
  execute(command: string): Promise<string>;
  modelDirectory(): Promise<string>;
  renderPdfPage(base64Pdf: string, pageIndex: number, widthPx: number): Promise<RenderedPdfPage>;
  decodeAudioToWav16k(base64Audio: string, mime: string): Promise<string>;
  startDictationAudio(id: string): Promise<void>;
  readDictationAudio(id: string, finish: boolean): Promise<string>;
  cancelDictationAudio(id: string): Promise<void>;
  compressAudioForSpeech?(inputPath: string, targetBitrate: number, targetSampleRate: number): Promise<string>;
};

function coreModule() {
  return requireNativeModule<NotatnikCore>('NotatnikCore');
}

export async function execute(command: Record<string, unknown>): Promise<any> {
  const result = await coreModule().execute(JSON.stringify(command));
  return JSON.parse(result);
}

export function modelDirectory(): Promise<string> {
  return coreModule().modelDirectory();
}

export function renderPdfPage(base64Pdf: string, pageIndex: number, widthPx: number): Promise<RenderedPdfPage> {
  return coreModule().renderPdfPage(base64Pdf, pageIndex, widthPx);
}

export function decodeAudioToWav16k(base64Audio: string, mime: string): Promise<string> {
  return coreModule().decodeAudioToWav16k(base64Audio, mime);
}

export function startDictationAudio(id: string): Promise<void> {
  return coreModule().startDictationAudio(id);
}

export function readDictationAudio(id: string, finish: boolean): Promise<string> {
  return coreModule().readDictationAudio(id, finish);
}

export async function cancelDictationAudio(id: string): Promise<void> {
  await coreModule().cancelDictationAudio(id);
}

export async function compressAudioForSpeech(
  inputPath: string,
  targetBitrate = 16000,
  targetSampleRate = 16000,
): Promise<string | null> {
  try {
    const mod = coreModule();
    if (typeof mod.compressAudioForSpeech !== 'function') return null;
    const clean = inputPath.startsWith('file://') ? inputPath.slice(7) : inputPath;
    return await mod.compressAudioForSpeech(clean, targetBitrate, targetSampleRate);
  } catch {
    return null;
  }
}
