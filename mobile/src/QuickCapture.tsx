import { createContext, useContext, useRef, useState, type ReactNode } from 'react';
import { View } from 'react-native';
import Animated, { Easing, FadeInDown } from 'react-native-reanimated';
import type { Book, Command, Media } from './model';
import type { useCore } from './useCore';
import { Action, Button, Icon, Txt, styles, useUI } from './ui';

type Capture = {
  command: Extract<Command, { op: 'captureQuickNote' }>;
  bookName: string;
};
type Status =
  | { kind: 'saving' }
  | { kind: 'failed'; capture: Capture }
  | { kind: 'saved'; bookName: string; id: string; at: number };

export const quickNoteEntrance = FadeInDown.duration(250).easing(Easing.out(Easing.cubic))
  .withInitialValues({ opacity: 0.5, transform: [{ translateY: 10 }] });

type PersistCapture = ReturnType<typeof useCore>['captureQuickNote'];

function useCaptureState(persist: PersistCapture) {
  const [text, setText] = useState('');
  const [clip, setClip] = useState<Media>();
  const [status, setStatus] = useState<Status>();
  const busy = useRef(false);
  const canSend = status?.kind !== 'saving' && status?.kind !== 'failed';
  const hasContent = !!text.trim() || !!clip;

  async function send(capture: Capture) {
    busy.current = true;
    setStatus({ kind: 'saving' });
    let committed = false;
    try {
      await persist(capture.command, id => {
        committed = true;
        setStatus({ kind: 'saved', bookName: capture.bookName, id, at: Date.now() });
      });
    } finally {
      busy.current = false;
      if (!committed) setStatus({ kind: 'failed', capture });
    }
  }

  function capture(book: Book, audio = clip) {
    if (busy.current || !canSend || (!text.trim() && !audio)) return;
    setText('');
    setClip(undefined);
    void send({ command: { op: 'captureQuickNote', bookId: book.id, text, audio }, bookName: book.name });
  }

  function retry() {
    if (!busy.current && status?.kind === 'failed') void send(status.capture);
  }

  function restore() {
    if (status?.kind !== 'failed' || hasContent) return;
    setText(status.capture.command.text);
    setClip(status.capture.command.audio);
    setStatus(undefined);
  }

  return { text, setText, clip, setClip, status, canSend, hasContent, capture, retry, restore };
}

type QuickCapture = ReturnType<typeof useCaptureState>;
const CaptureContext = createContext<QuickCapture | null>(null);

export function QuickCaptureProvider({ persist, children }: { persist: PersistCapture; children: ReactNode }) {
  const quick = useCaptureState(persist);
  return <CaptureContext.Provider value={quick}>{children}</CaptureContext.Provider>;
}

export function useQuickCapture() {
  const quick = useContext(CaptureContext);
  if (!quick) throw new Error('Missing QuickCaptureProvider');
  return quick;
}

export function QuickCaptureFeedback({ quick, books }: { quick: QuickCapture; books: Book[] }) {
  const { c, t, reduced } = useUI();
  const { status, hasContent, retry, restore } = quick;
  if (!status) return null;
  const saving = status.kind === 'saving';
  return <Animated.View key={status.kind} entering={reduced ? undefined : quickNoteEntrance}
    style={[styles.row, { flexWrap: 'wrap', gap: 7, minHeight: 32, paddingHorizontal: 8, borderRadius: 9,
      backgroundColor: saving ? c.wash : c.tint }]}>
    <Icon name={saving ? 'arrow-up-outline' : status.kind === 'saved' ? 'checkmark' : 'alert-circle-outline'}
      size={16} color={saving ? c.dim : c.accent} />
    <Txt accessibilityLiveRegion="polite" style={[styles.small, { flexShrink: 1, color: saving ? c.dim : c.accent }]}>
      {status.kind === 'saved' ? `${t('Zapisano w skrzynce', 'Saved to inbox')} · ${status.bookName}`
        : saving ? t('Zapisywanie w tle…', 'Saving in the background…')
          : t('Nie zapisano szybkiej notatki.', 'Quick note couldn’t be saved.')}
    </Txt>
    {status.kind === 'failed' && <>
      {books.some(book => book.id === status.capture.command.bookId && !book.readOnly) &&
        <Button label={t('Ponów', 'Retry')} onPress={retry} />}
      {!hasContent && <Button label={t('Przywróć do pola', 'Restore to editor')} onPress={restore} />}
    </>}
  </Animated.View>;
}

export function QuickCaptureClip({ quick }: { quick: QuickCapture }) {
  const { c, t } = useUI();
  if (!quick.clip) return null;
  return <View style={styles.row}>
    <Icon name="mic-outline" color={c.accent} size={16} />
    <Txt muted style={styles.grow} numberOfLines={1}>{quick.clip.title}</Txt>
    <Action icon="close" label={t('Usuń nagranie', 'Remove recording')} onPress={() => quick.setClip(undefined)} />
  </View>;
}
