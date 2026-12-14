import { Paths } from 'expo-file-system';
import * as LegacyFS from 'expo-file-system/legacy';
import { initLlama, type LlamaContext, type ToolCall } from 'llama.rn';
import { AppState, Platform } from 'react-native';
import {
  buildSystemPrompt,
  humanToolLabel,
  normalizeGemma3Messages,
  parseGemmaFallback,
  type ChatTurnMsg,
} from './aiHelpers';
import { execute, modelDirectory } from './native';

export { buildSystemPrompt, humanToolLabel, normalizeGemma3Messages, parseGemmaFallback };

const MODEL_FILENAME = 'huihui-ai_gemma-3-1b-it-abliterated-Q4_K_M.gguf';
const MODEL_URL =
  'https://huggingface.co/bartowski/huihui-ai_gemma-3-1b-it-abliterated-GGUF/resolve/main/huihui-ai_gemma-3-1b-it-abliterated-Q4_K_M.gguf';
const MIN_MODEL_BYTES = 350 * 1024 * 1024;
const REQUIRED_FREE_BYTES = 1_100_000_000;
const IDLE_STANDBY_MS = 300_000;
const MAX_TOOL_STEPS = 6;

export type AiRuntimeStatus =
  | { kind: 'off' }
  | { kind: 'downloading'; progress: number; detail: string }
  | { kind: 'loading'; detail: string }
  | { kind: 'ready'; detail: string }
  | { kind: 'standby' }
  | { kind: 'error'; message: string };

export type HistoryTurn = { role: 'user' | 'assistant'; content: string };

export type AgentWidget = {
  kind: 'album' | 'pdf' | 'calendar' | 'audio' | 'note' | 'sheet';
  noteId: string;
  mediaId?: string;
  title?: string;
  noteTitle?: string;
  bookName?: string;
  bookColor?: string;
  emoji?: string;
  excerpt?: string;
  photoCount?: number;
  page?: number;
  pages?: number;
  date?: string;
  line?: number;
  text?: string;
};

export type TurnCallbacks = {
  onStatus: (status: AiRuntimeStatus) => void;
  onThinkingDelta: (delta: string) => void;
  onTextDelta: (delta: string) => void;
  onToolStart: (callId: string, name: string, label: string) => void;
  onToolDone: (callId: string, summary: string, ok: boolean, widgets: AgentWidget[], mutated: boolean) => void;
};

let llamaCtx: LlamaContext | null = null;
let status: AiRuntimeStatus = { kind: 'off' };
let idleTimer: ReturnType<typeof setTimeout> | null = null;
let cancelled = false;
let activeDownload: LegacyFS.DownloadResumable | null = null;
let appStateWired = false;

const statusListeners = new Set<(s: AiRuntimeStatus) => void>();

function emitStatus(next: AiRuntimeStatus) {
  status = next;
  statusListeners.forEach(fn => fn(next));
}

export function getAiStatus() {
  return status;
}

export function onAiStatus(fn: (s: AiRuntimeStatus) => void) {
  statusListeners.add(fn);
  fn(status);
  return () => { statusListeners.delete(fn); };
}

function toFileUri(path: string) {
  return path.startsWith('file://') ? path : `file://${path}`;
}

function scheduleStandby() {
  if (idleTimer) clearTimeout(idleTimer);
  idleTimer = setTimeout(() => {
    void unloadAiModel();
  }, IDLE_STANDBY_MS);
}

export async function unloadAiModel() {
  if (idleTimer) {
    clearTimeout(idleTimer);
    idleTimer = null;
  }
  const current = llamaCtx;
  llamaCtx = null;
  if (current) {
    await current.release().catch(() => {});
    emitStatus({ kind: 'standby' });
  }
}

export function stopAiGeneration() {
  cancelled = true;
  if (llamaCtx) {
    void llamaCtx.stopCompletion().catch(() => {});
  }
  if (activeDownload) {
    void activeDownload.pauseAsync().catch(() => {});
  }
}

function ensureAppStateListener() {
  if (appStateWired) return;
  appStateWired = true;
  AppState.addEventListener('change', state => {
    if (state === 'background') {
      stopAiGeneration();
      void unloadAiModel();
    }
  });
}

async function modelFilePath(): Promise<string> {
  const base = await modelDirectory();
  const dir = `${base}/gemma-3`;
  await LegacyFS.makeDirectoryAsync(toFileUri(dir), { intermediates: true }).catch(() => {});
  return `${dir}/${MODEL_FILENAME}`;
}

async function ensureModelFile(en: boolean): Promise<string> {
  const path = await modelFilePath();
  const uri = toFileUri(path);
  const info = await LegacyFS.getInfoAsync(uri);
  if (info.exists && !info.isDirectory && (info.size ?? 0) >= MIN_MODEL_BYTES) {
    return path;
  }

  const freeSpace = Paths.availableDiskSpace;
  if (typeof freeSpace === 'number' && freeSpace > 0 && freeSpace < REQUIRED_FREE_BYTES) {
    throw new Error(
      en
        ? 'Not enough free storage (~1.1 GB needed for Gemma 3 1B).'
        : 'Za mało wolnego miejsca (potrzebne ok. 1,1 GB na model Gemma 3 1B).',
    );
  }

  const partUri = `${uri}.part`;
  let lastPct = -1;
  const dl = LegacyFS.createDownloadResumable(
    MODEL_URL,
    partUri,
    {},
    prog => {
      const total = prog.totalBytesExpectedToWrite || 806_000_000;
      const pct = Math.min(99, Math.round((prog.totalBytesWritten / total) * 100));
      if (pct !== lastPct) {
        lastPct = pct;
        const mbDone = Math.round(prog.totalBytesWritten / (1024 * 1024));
        const mbTot = Math.round(total / (1024 * 1024));
        emitStatus({
          kind: 'downloading',
          progress: pct,
          detail: en ? `Downloading Gemma 3 1B · ${mbDone} / ${mbTot} MB` : `Pobieranie Gemma 3 1B · ${mbDone} / ${mbTot} MB`,
        });
      }
    },
  );
  activeDownload = dl;
  try {
    const res = await dl.downloadAsync();
    if (cancelled) throw new Error(en ? 'Download paused.' : 'Pobieranie wstrzymane.');
    if (!res || (res.status !== 200 && res.status !== 206)) {
      throw new Error(en ? 'Could not download Gemma 3 1B.' : 'Nie udało się pobrać modelu Gemma 3 1B.');
    }
    await LegacyFS.deleteAsync(uri, { idempotent: true }).catch(() => {});
    await LegacyFS.moveAsync({ from: partUri, to: uri });
    return path;
  } finally {
    activeDownload = null;
  }
}

export async function ensureAiReady(en: boolean): Promise<LlamaContext> {
  ensureAppStateListener();
  if (llamaCtx) {
    scheduleStandby();
    return llamaCtx;
  }
  const path = await ensureModelFile(en);
  emitStatus({
    kind: 'loading',
    detail: en ? 'Starting Gemma 3 1B…' : 'Uruchamianie Gemma 3 1B…',
  });
  // Pixel 7a (Tensor G2 8GB) & iPhone safe config: mmap + q8_0 KV cache + 4096 ctx
  llamaCtx = await initLlama({
    model: path,
    use_mmap: true,
    use_mlock: false,
    n_ctx: 4096,
    n_batch: 512,
    n_threads: 4,
    cache_type_k: 'q8_0',
    cache_type_v: 'q8_0',
    n_gpu_layers: Platform.OS === 'ios' ? 99 : 0,
  });
  emitStatus({
    kind: 'ready',
    detail: Platform.OS === 'ios' ? 'Gemma 3 1B · Metal' : 'Gemma 3 1B · ARM64',
  });
  scheduleStandby();
  return llamaCtx;
}

export function warmupAi(en: boolean) {
  cancelled = false;
  void ensureAiReady(en).catch(err => {
    emitStatus({ kind: 'error', message: err instanceof Error ? err.message : String(err) });
  });
}

export async function runAgentTurn(params: {
  history: HistoryTurn[];
  scopeBookId?: string;
  scopeBookName?: string;
  language: 'pl' | 'en';
  voiceMode: boolean;
  callbacks: TurnCallbacks;
}): Promise<string> {
  cancelled = false;
  const en = params.language === 'en';
  const context = await ensureAiReady(en);
  if (cancelled) return '';

  const now = new Date();
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  const system = buildSystemPrompt(today, params.scopeBookName, en, params.voiceMode);

  const messages: ChatTurnMsg[] = [
    { role: 'system', content: system },
    ...params.history.slice(-10).map(h => ({ role: h.role, content: h.content })),
  ];

  const seenWidgets = new Set<string>();
  let finalAnswer = '';

  for (let step = 0; step < MAX_TOOL_STEPS; step++) {
    if (cancelled) break;
    let stepContent = '';
    let rawBuf = '';
    let suppressed = false;
    let stepReasoning = '';
    let stepToolCalls: ToolCall[] = [];

    const result = await context.completion(
      {
        messages: normalizeGemma3Messages(messages),
        jinja: true,
        temperature: 0.3,
        top_p: 0.9,
        n_predict: 1024,
      },
      data => {
        if (cancelled) return;
        if (data.reasoning_content) {
          stepReasoning += data.reasoning_content;
          params.callbacks.onThinkingDelta(data.reasoning_content);
        }
        const piece = data.content || (!data.reasoning_content && !data.tool_calls?.length ? data.token : '');
        if (piece) {
          rawBuf += piece;
          const trimmedStart = rawBuf.trimStart();
          if (
            rawBuf.includes('<tool_call') ||
            rawBuf.includes('<|tool_call') ||
            rawBuf.includes('<thought') ||
            rawBuf.includes('<|thought') ||
            trimmedStart.startsWith('```tool_call') ||
            trimmedStart.startsWith('```json') ||
            trimmedStart.startsWith('{"name"') ||
            (trimmedStart.startsWith('<') && rawBuf.length < 16)
          ) {
            suppressed = true;
          }
          if (!suppressed) {
            stepContent += piece;
            params.callbacks.onTextDelta(piece);
          }
        }
        if (data.tool_calls?.length) {
          stepToolCalls = data.tool_calls;
        }
      },
    );

    scheduleStandby();
    if (cancelled) break;

    if (!stepToolCalls.length && result.tool_calls?.length) {
      stepToolCalls = result.tool_calls;
    }
    if (!rawBuf && (result.content || result.text)) {
      rawBuf = result.content || result.text || '';
    }
    if (!stepReasoning && result.reasoning_content) {
      stepReasoning = result.reasoning_content;
    }

    if (suppressed || !stepToolCalls.length) {
      const fb = parseGemmaFallback(rawBuf || result.text || stepContent);
      if (fb.reasoning && !stepReasoning) {
        stepReasoning = fb.reasoning;
        params.callbacks.onThinkingDelta(fb.reasoning);
      }
      if (!stepToolCalls.length && fb.toolCalls.length) {
        stepToolCalls = fb.toolCalls;
        stepContent = fb.text;
      } else if (suppressed && fb.text && !stepToolCalls.length) {
        const unsent = fb.text.startsWith(stepContent) ? fb.text.slice(stepContent.length) : fb.text;
        stepContent = fb.text;
        if (unsent) params.callbacks.onTextDelta(unsent);
      }
    }

    if (!stepToolCalls.length) {
      finalAnswer = stepContent.trim();
      break;
    }

    const replayLines: string[] = [];
    if (stepContent.trim()) replayLines.push(stepContent.trim());
    for (const tc of stepToolCalls) {
      let parsedArgs: unknown = {};
      try {
        parsedArgs = JSON.parse(tc.function.arguments || '{}');
      } catch {
        parsedArgs = {};
      }
      replayLines.push(`<tool_call>${JSON.stringify({ name: tc.function.name, arguments: parsedArgs })}</tool_call>`);
    }
    messages.push({
      role: 'assistant',
      content: replayLines.join('\n'),
    });

    for (let i = 0; i < stepToolCalls.length; i++) {
      if (cancelled) break;
      const tc = stepToolCalls[i];
      const callId = tc.id || `call_${step}_${i}`;
      const name = tc.function.name;
      let parsedArgs: Record<string, unknown> = {};
      try {
        parsedArgs = JSON.parse(tc.function.arguments || '{}');
      } catch {
        parsedArgs = {};
      }
      params.callbacks.onToolStart(callId, name, humanToolLabel(name, parsedArgs, en));
      try {
        const res = await execute({
          op: 'agentTool',
          name,
          args: parsedArgs,
          today,
          language: params.language,
          ...(params.scopeBookId ? { bookId: params.scopeBookId } : {}),
        });
        const freshWidgets: AgentWidget[] = [];
        for (const w of (res.widgets ?? []) as AgentWidget[]) {
          const key = `${w.kind}:${w.noteId}:${w.mediaId ?? ''}:${w.page ?? 0}`;
          if (!seenWidgets.has(key)) {
            seenWidgets.add(key);
            freshWidgets.push(w);
          }
        }
        params.callbacks.onToolDone(
          callId,
          String(res.summary || (en ? 'Done' : 'Gotowe')),
          true,
          freshWidgets,
          Boolean(res.mutated),
        );
        messages.push({
          role: 'tool',
          name,
          content: JSON.stringify(res.result ?? {}),
        });
      } catch (err) {
        const errMsg = err instanceof Error ? err.message : String(err);
        params.callbacks.onToolDone(callId, errMsg, false, [], false);
        messages.push({
          role: 'tool',
          name,
          content: JSON.stringify({ error: errMsg }),
        });
      }
    }

    if (step + 1 === MAX_TOOL_STEPS) {
      messages.push({
        role: 'user',
        content: en
          ? 'Summarize your answer now based on the tool results above.'
          : 'Podsumuj teraz odpowiedź na podstawie powyższych wyników.',
      });
    }
  }
  return finalAnswer;
}
