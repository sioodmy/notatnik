import { requireNativeModule, requireNativeViewManager } from 'expo-modules-core';
import type { ViewProps } from 'react-native';
import type { Attachment } from './model';
import type { Element, Sample, Tool } from './canvasScene';

type Props = ViewProps & {
  scene: string;
  files: string;
  selection: string[];
  options: Record<string, unknown>;
  navigation: { key: number; y?: number };
  onCanvasGesture: (event: { nativeEvent: { tool: Tool; samples: Sample[]; zoom: number; taps: number; style: Partial<Element> } }) => void;
  onCanvasAction: (event: { nativeEvent: { action: string; x?: number; y?: number } }) => void;
};

type Progress = { phase: 'checking' | 'downloading' | 'loading' | 'recognizing'; fraction: number };
type CanvasNativeModule = {
  canvasPreviews(scene: string, budget: number): Promise<Attachment[]>;
  canvasPDF(scene: string): Promise<string>;
  canvasMath(source: string): Promise<string>;
  copyCanvasText(text: string): Promise<void>;
  canvasPasteboard(): Promise<{ text: string } | { data: string; width: number; height: number; mime: string } | null>;
  cancelCanvasOCR(): Promise<void>;
  canvasCrop(data: string, region: number[]): Promise<{ data: string; width: number; height: number }>;
  recognizeCanvas(scene: string, ids: string[], mode: 'text' | 'formula'): Promise<string>;
  addListener(event: 'onCanvasOCRProgress', handler: (progress: Progress) => void): { remove(): void };
};

let view: ReturnType<typeof requireNativeViewManager<Props>> | undefined;
export function getCanvasView() {
  return view ??= requireNativeViewManager<Props>('NotatnikCore', 'CanvasView');
}
export function canvasNative() {
  return requireNativeModule<CanvasNativeModule>('NotatnikCore');
}
