import { requireNativeModule } from 'expo-modules-core';

export type RenderedPdfPage = {
  data: string;
  width: number;
  height: number;
  pageCount: number;
};

type NotatnikCore = {
  execute(command: string): Promise<string>;
  parseFeed?(base64: string, url: string, contentType: string): Promise<string>;
  extractArticle?(base64: string, url: string, contentType: string): Promise<string>;
  feedArticle?(feedJson: string, itemId: string): Promise<string>;
  mergeArticle?(fallbackJson: string, extractedJson: string): Promise<string>;
  modelDirectory(): Promise<string>;
  renderPdfPage(base64Pdf: string, pageIndex: number, widthPx: number): Promise<RenderedPdfPage>;
  decodeAudioToWav16k(base64Audio: string, mime: string): Promise<string>;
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

export async function parseFeed(base64: string, url: string, contentType: string): Promise<any> {
  const mod = coreModule();
  if (typeof mod.parseFeed !== 'function') throw new Error('feed-unsupported');
  return JSON.parse(await mod.parseFeed(base64, url, contentType));
}

export async function extractArticle(base64: string, url: string, contentType: string): Promise<any> {
  const mod = coreModule();
  if (typeof mod.extractArticle !== 'function') throw new Error('feed-unsupported');
  return JSON.parse(await mod.extractArticle(base64, url, contentType));
}

export async function feedArticle(feedJson: string, itemId: string): Promise<any> {
  const mod = coreModule();
  if (typeof mod.feedArticle !== 'function') throw new Error('feed-unsupported');
  return JSON.parse(await mod.feedArticle(feedJson, itemId));
}

export async function mergeArticle(fallbackJson: string, extractedJson: string): Promise<any> {
  const mod = coreModule();
  if (typeof mod.mergeArticle !== 'function') throw new Error('feed-unsupported');
  return JSON.parse(await mod.mergeArticle(fallbackJson, extractedJson));
}

export function renderPdfPage(base64Pdf: string, pageIndex: number, widthPx: number): Promise<RenderedPdfPage> {
  return coreModule().renderPdfPage(base64Pdf, pageIndex, widthPx);
}

export function decodeAudioToWav16k(base64Audio: string, mime: string): Promise<string> {
  return coreModule().decodeAudioToWav16k(base64Audio, mime);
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
