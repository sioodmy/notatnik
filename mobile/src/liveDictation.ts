import { Buffer } from 'buffer';
import { DictationChunks } from './dictationAudio';
import { cancelDictationAudio, readDictationAudio, startDictationAudio } from './native';
import { transcribeDictationChunk } from './whisperRuntime';

export function startLiveDictation(id: string, language: 'pl' | 'en', onText: (text: string) => void, onError: (error: unknown) => void) {
  const chunks = new DictationChunks();
  const controller = new AbortController();
  const pending = new Set<Promise<void>>();
  const signal = controller.signal;
  const opened = startDictationAudio(id);
  let reading: Promise<void> | undefined;
  let timer: ReturnType<typeof setTimeout>;
  let finishing = false;
  let stopped: Promise<void> | undefined;

  const cancel = async () => {
    controller.abort();
    clearTimeout(timer);
    await opened.catch(() => {});
    await cancelDictationAudio(id).catch(() => {});
  };
  const failed = (error: unknown) => {
    if (signal.aborted) return;
    void cancel().then(() => onError(error));
  };

  const read = async (finish: boolean) => {
    const encoded = await readDictationAudio(id, finish);
    if (signal.aborted) return;
    const bytes = Buffer.from(encoded, 'base64');
    const samples = new Int16Array(bytes.length / 2);
    for (let i = 0; i < samples.length; i++) samples[i] = bytes.readInt16LE(i * 2);
    for (const chunk of chunks.push(samples, finish)) {
      const task = transcribeDictationChunk(chunk, language, signal)
        .then(text => { if (!signal.aborted && text) onText(text); })
        .catch(failed)
        .finally(() => pending.delete(task));
      pending.add(task);
    }
  };

  const poll = () => {
    if (signal.aborted || finishing) return;
    reading = read(false).catch(failed).finally(() => {
      if (!signal.aborted && !finishing) timer = setTimeout(poll, 120);
    });
  };
  void opened.then(poll, failed);

  return {
    cancel,
    stop: () => {
      if (!stopped) {
        finishing = true;
        clearTimeout(timer);
        stopped = (async () => {
          await opened;
          await reading;
          if (!signal.aborted) await read(true);
          await Promise.all(pending);
        })().catch(failed);
      }
      return stopped;
    },
  };
}
