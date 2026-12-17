import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, AppState } from 'react-native';
import { clearStaging } from './files';
import { expandSnapshot, redact, type Invitation, type SnapshotUpdate, type Command, type Snapshot } from './model';
import { execute } from './native';

function explain(op: Command['op'], english: boolean) {
  const t = (pl: string, en: string) => english ? en : pl;
  switch (op) {
    case 'connect':
    case 'invite': return t('Sprawdź lokalny adres IP i port. Włącz LAN lub Tailscale i zezwól na dostęp do sieci lokalnej.', 'Check the local IP and port. Enable LAN or Tailscale and allow local network access.');
    case 'join':
    case 'sync': return t('Otwórz obie aplikacje. Sprawdź sieć i ważność zaproszenia, a następnie ponów.', 'Keep both apps open, check your network and invitation, then retry.');
    case 'unlock': return t('Sprawdź hasło lub PIN i spróbuj ponownie.', 'Check your password or PIN and try again.');
    case 'protect': return t('Odblokuj notatnik i sprawdź, czy masz aktualną wersję notatki.', 'Unlock the notebook and make sure the note is up to date.');
    case 'import': return t('Sprawdź, czy to poprawna kopia JSON z Sputnika i czy urządzenie ma wolne miejsce.', 'Check that this is a valid Sputnik JSON backup and the device has free space.');
    case 'deleteBook': return t('Sprawdź, czy wpisana nazwa dokładnie odpowiada aktualnej nazwie notatnika, i spróbuj ponownie.', 'Check that the name you typed exactly matches the current notebook name, then try again.');
    case 'saveNote': return t('Nie zapisano zmian. Sprawdź limit mediów (24 MiB na notatnik), wolne miejsce i wersję notatki. Twój szkic pozostaje w edytorze.', 'Could not save. Check the 24 MiB notebook media limit, free space and note revision. The draft is still in the editor.');
    default: return t('Sprawdź dostęp do notatnika, wolne miejsce i spróbuj ponownie.', 'Check notebook access and free space, then try again.');
  }
}

const idleTimeout = 5 * 60_000;

export function useCore(onLock: () => void, editing?: string) {
  const [data, setData] = useState<Snapshot>();
  const [previewTheme, setPreviewTheme] = useState<string>();
  const [failed, setFailed] = useState(false);
  const [covered, setCovered] = useState(AppState.currentState !== 'active');
  const [syncErrors, setSyncErrors] = useState<string[]>([]);
  const latest = useRef<Snapshot | undefined>(undefined);
  const settingsPending = useRef(false);
  const generation = useRef(0);
  const locking = useRef(false);
  const lastTouch = useRef(Date.now());
  const callback = useRef(onLock);
  callback.current = onLock;
  const isEditing = useRef(editing);
  isEditing.current = editing;
  const touch = useCallback(() => { lastTouch.current = Date.now(); }, []);

  const mutate = useCallback(async (command: Command, quiet = false, onCreated?: (id: string) => void) => {
    const epoch = generation.current;
    if (locking.current && command.op !== 'lock') return;
    const savingSettings = command.op === 'settings';
    const base = latest.current;
    if (savingSettings) {
      if (settingsPending.current) return;
      settingsPending.current = true;
      if (command.theme !== base?.settings.theme) setPreviewTheme(command.theme);
    }
    try {
      const snapshotBase = base?.snapshotToken ?? null;
      let update: (SnapshotUpdate & { invitation?: Invitation }) | null;
      if (command.op === 'saveNote' && command.base && command.media === command.base.media && command.media.length) {
        const response = await execute({...command, base:undefined, media:[], inheritMedia:true, snapshotBase});
        if (generation.current !== epoch) return;
        update = response.needsMedia ? await execute({...command, snapshotBase}) : response;
      } else {
        update = await execute({...command, snapshotBase});
      }
      // Capture can acknowledge the public inbox entry even if a lock invalidated the snapshot.
      if (onCreated && update?.createdId) onCreated(update.createdId);
      // Results queued before a lock may still contain plaintext private notes.
      if (generation.current !== epoch) return;
      if (command.op === 'lock') locking.current = false;
      if (command.op === 'sync' || command.op === 'disconnect' || command.op === 'deleteBook') {
        setSyncErrors(ids => ids.includes(command.bookId) ? ids.filter(id => id !== command.bookId) : ids);
      }
      if (!update) return latest.current;
      const { invitation, ...rows } = update;
      const snapshot = expandSnapshot(rows, base);
      latest.current = snapshot;
      setData(snapshot);
      setFailed(false);
      return invitation ? { ...snapshot, invitation } : snapshot;
    } catch {
      if (generation.current !== epoch) return;
      if (!latest.current || command.op === 'lock') setFailed(true);
      if (command.op === 'sync') {
        setSyncErrors(ids => ids.includes(command.bookId) ? ids : [...ids, command.bookId]);
      }
      if (quiet || AppState.currentState !== 'active') return;
      const english = latest.current?.settings.language === 'en';
      Alert.alert(english ? 'Could not complete action' : 'Operacja nie powiodła się', explain(command.op, english));
    } finally {
      if (savingSettings) {
        settingsPending.current = false;
        setPreviewTheme(undefined);
      }
    }
  }, []);

  const captureQuickNote = useCallback((
    command: Extract<Command, { op: 'captureQuickNote' }>,
    onCreated: (id: string) => void,
  ) => mutate(command, true, onCreated), [mutate]);

  const lock = useCallback(() => {
    generation.current++;
    locking.current = true;
    setPreviewTheme(undefined);
    callback.current();
    if (latest.current) {
      latest.current = redact(latest.current);
      setData(latest.current);
    }
    void mutate({ op: 'lock' }, true);
  }, [mutate]);

  useEffect(() => {
    clearStaging();
    void mutate({ op: 'snapshot' }, true);
    let lastRefresh = 0;
    let lastSync = 0;
    let syncing = false;
    let offline = false;
    async function tick() {
      const current = latest.current;
      if (!current || AppState.currentState !== 'active' || locking.current) return;
      const now = Date.now();
      if (now - lastTouch.current >= idleTimeout && current.books.some(b => b.unlocked)) {
        lock();
        return;
      }
      const connected = current.books.filter(b => b.connected && (!isEditing.current || b.id === isEditing.current));
      if (syncing || !connected.length) return;
      const epoch = generation.current;
      syncing = true;
      try {
        if (now - lastSync >= (isEditing.current ? (offline ? 15_000 : 1800) : 60_000)) {
          lastSync = now;
          for (const book of connected) {
            if (generation.current !== epoch || AppState.currentState !== 'active') break;
            offline = !(await mutate({ op: 'sync', bookId: book.id, changesOnly: true }, true));
          }
        } else if (now - lastRefresh > 15_000) {
          // Incoming peer changes do not require a local command.
          lastRefresh = now;
          await mutate({ op: 'snapshot', changesOnly:true }, true);
        }
      } finally {
        syncing = false;
      }
    }
    const timer = setInterval(tick, 2000);
    const sub = AppState.addEventListener('change', state => {
      setCovered(state !== 'active');
      if (state === 'background') lock();
      if (state === 'active') {
        lastSync = 0;
        if (!locking.current) void mutate({ op: 'snapshot' }, true);
        void tick();
      }
    });
    return () => {
      sub.remove();
      clearInterval(timer);
      generation.current++;
    };
  }, [lock, mutate]);
  return { data, previewTheme, failed, covered, syncErrors, mutate, captureQuickNote, lock, touch };
}
