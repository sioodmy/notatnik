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
