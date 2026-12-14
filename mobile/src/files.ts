import { randomUUID } from 'expo-crypto';
import * as DocumentPicker from 'expo-document-picker';
import { Directory, File, Paths } from 'expo-file-system';
import * as Sharing from 'expo-sharing';
import type { Attachment } from './model';

// The native audio player and share sheet need local files. Only stage a copy
// on demand, outside Documents; remove it again after use or on cold start.
const staging = new Directory(Paths.cache, 'notatnik-stage');

export function clearStaging() {
  try {
    if (staging.exists) staging.delete();
  } catch {
    // The OS may already have evicted these temporary files.
  }
}

export function removeCached(uri?: string | null) {
  if (!uri?.startsWith(`${Paths.cache.uri.replace(/\/$/, '')}/`)) return;
  try {
    const file = new File(uri);
    if (file.exists) file.delete();
  } catch {
    // Cache eviction can race cleanup.
  }
}

function temporary(ext: string) {
  staging.create({ idempotent: true });
  return new File(staging, `Notatnik-${randomUUID()}.${ext}`);
}

const audioExt: Record<string, string> = {
  'audio/mpeg': 'mp3', 'audio/mp3': 'mp3', 'audio/wav': 'wav', 'audio/x-wav': 'wav',
  'audio/mp4': 'm4a', 'audio/m4a': 'm4a', 'audio/x-m4a': 'm4a', 'audio/aac': 'aac',
  'audio/webm': 'webm', 'audio/ogg': 'ogg',
};

export function stageAudio(file: Attachment) {
  const path = temporary(audioExt[file.mime] ?? 'm4a');
  path.write(file.data, { encoding: 'base64' });
  return path;
}

export async function shareBackup(json: string) {
  if (!await Sharing.isAvailableAsync()) throw new Error('share');
  const file = temporary('json');
  try {
    file.write(json);
    await Sharing.shareAsync(file.uri, { mimeType: 'application/json', UTI: 'public.json' });
  } finally {
    removeCached(file.uri);
  }
}

export async function pickBackup() {
  const pick = await DocumentPicker.getDocumentAsync({ type: ['application/json', 'text/plain'], copyToCacheDirectory: true });
  if (pick.canceled) return;
  const file = new File(pick.assets[0].uri);
  try {
    return await file.text();
  } finally {
    removeCached(file.uri);
  }
}

export async function readAudio(uri: string, limit: number, mime = 'audio/mp4'): Promise<Attachment> {
  const file = new File(uri);
  try {
    if (!file.size || file.size > limit || !audioExt[mime]) throw new Error('audio');
    const data = await file.base64();
    const canonical = mime === 'audio/x-wav' ? 'audio/wav' : mime === 'audio/x-m4a' ? 'audio/mp4' : mime;
    return { data, mime: canonical };
  } finally {
    removeCached(uri);
  }
}

export async function readPdf(uri: string, limit: number): Promise<string> {
  const file = new File(uri);
  try {
    if (!file.size || file.size > limit) throw new Error('pdf-size');
    const data = await file.base64();
    // Base64 of "%PDF-" starts with "JVBERi0"
    if (!data.startsWith('JVBERi0')) throw new Error('pdf-header');
    return data;
  } finally {
    removeCached(uri);
  }
}

export async function sharePdf(title: string, file: Attachment) {
  if (!await Sharing.isAvailableAsync()) throw new Error('share');
  const safe = (title.replace(/[^a-zA-Z0-9._-]+/g, '_').replace(/^_+|_+$/g, '') || 'Dokument').slice(0, 60);
  staging.create({ idempotent: true });
  const target = new File(staging, safe.toLowerCase().endsWith('.pdf') ? safe : `${safe}.pdf`);
  try {
    target.write(file.data, { encoding: 'base64' });
    await Sharing.shareAsync(target.uri, { mimeType: 'application/pdf', UTI: 'com.adobe.pdf' });
  } finally {
    removeCached(target.uri);
  }
}
