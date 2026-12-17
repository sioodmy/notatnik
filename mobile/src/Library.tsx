import { useMemo, useRef, useState } from 'react';
import { Alert, Image, Pressable, ScrollView, StyleSheet, View } from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';
import { pickBackup, shareBackup } from './files';
import { execute } from './native';
import type { Book, Mutate, Note, Settings, Snapshot } from './model';
import { Paragraph } from './NoteView';
import { mediaPattern } from './text';
import { ThemeGallery } from './ThemeGallery';
import { Action, Button, Field, Group, Icon, Row, Segments, Sheet, Txt, styles, useUI, type IconName } from './ui';

export type Panel =
  | { kind: 'library' | 'settings' | 'join' | 'create' | 'destination' }
  | { kind: 'rename' | 'sync'; bookId: string }
  | { kind: 'unlock'; bookId: string; protect?: Note }
  | { kind: 'note'; id: string };

function useNoteCounts(notes: Note[]) {
  return useMemo(() => {
    const counts = new Map<string, number>();
    let total = 0;
    for (const note of notes) {
      if (note.inbox) continue;
      counts.set(note.bookId, (counts.get(note.bookId) ?? 0) + 1);
      total++;
    }
    return { counts, total };
  }, [notes]);
}

export type LibraryMode = 'today' | 'notes' | 'calendar' | 'inbox';

export function LibrarySidebar({ data, width, bookId, mode, today, calendar, select, navigate, blocked }: {
  data: Snapshot;
  width: number;
  bookId?: string;
  mode: LibraryMode;
  today: () => void;
  calendar: () => void;
  select: (id?: string) => void;
  navigate: (panel: Panel) => void;
  blocked: boolean;
}) {
  const { c, t } = useUI();
  const { counts, total } = useNoteCounts(data.notes);
  return <SafeAreaView edges={['top', 'bottom']} style={[sidebarStyles.sidebar, { width, backgroundColor: c.wash, borderColor: c.line }]}
    pointerEvents={blocked ? 'none' : 'auto'} accessibilityElementsHidden={blocked}
    importantForAccessibility={blocked ? 'no-hide-descendants' : 'auto'}>
    <View style={[styles.row, sidebarStyles.brand]}>
      <Image source={require('../assets/icon.png')} accessibilityIgnoresInvertColors style={sidebarStyles.logo} />
      <Txt style={styles.heading}>Sputnik</Txt>
    </View>
    <ScrollView style={styles.grow} contentContainerStyle={sidebarStyles.items}>
      <SidebarItem icon="home-outline" label={t('Dzisiaj', 'Today')} selected={mode === 'today'} onPress={today} />
      <SidebarItem icon="albums-outline" label={t('Wszystkie', 'All notes')} count={total}
        selected={mode === 'notes' && !bookId} onPress={() => select()} />
      <SidebarItem icon="calendar-clear-outline" label={t('Kalendarz', 'Calendar')} selected={mode === 'calendar'} onPress={calendar} />
      <View style={[styles.row, sidebarStyles.group]}>
        <Txt muted accessibilityRole="header" style={[styles.grow, sidebarStyles.groupLabel]}>{t('Notatniki', 'Notebooks')}</Txt>
        <Action icon="add" label={t('Nowy notatnik', 'New notebook')} color={c.accent} size={20}
          onPress={() => navigate({ kind: 'create' })} />
      </View>
      {data.books.map(book => <SidebarItem key={book.id} icon="book" color={book.color} label={book.name}
        count={counts.get(book.id) ?? 0} selected={(mode === 'notes' || mode === 'inbox') && book.id === bookId}
        onPress={() => select(book.id)} />)}
    </ScrollView>
    <View style={[sidebarStyles.footer, { borderColor: c.line }]}>
      <SidebarItem icon="qr-code-outline" label={t('Dołącz do notatnika', 'Join notebook')} onPress={() => navigate({ kind: 'join' })} />
      <SidebarItem icon="settings-outline" label={t('Ustawienia', 'Settings')} onPress={() => navigate({ kind: 'settings' })} />
    </View>
  </SafeAreaView>;
}

function SidebarItem({ icon, label, count, color, selected, onPress }: {
  icon: IconName; label: string; count?: number; color?: string; selected?: boolean; onPress: () => void;
}) {
  const { c } = useUI();
  return <Pressable accessibilityRole="button" accessibilityState={{ selected }} onPress={onPress}
    style={({ pressed }) => [styles.row, sidebarStyles.item, { backgroundColor: selected || pressed ? c.tint : undefined }]}>
    <Icon name={icon} size={18} color={color ?? (selected ? c.accent : c.dim)} />
    <Txt numberOfLines={1} style={[styles.grow, { fontSize: 15, fontWeight: selected ? '600' : '500', color: selected ? c.accent : c.ink }]}>{label}</Txt>
    {count !== undefined && <Txt muted style={sidebarStyles.count}>{count}</Txt>}
  </Pressable>;
}

const sidebarStyles = StyleSheet.create({
  sidebar: { borderRightWidth: StyleSheet.hairlineWidth },
  brand: { minHeight: 62, paddingHorizontal: 20, gap: 10 },
  logo: { width: 30, height: 30, borderRadius: 8 },
  items: { paddingHorizontal: 10, paddingVertical: 8, gap: 2 },
  item: { minHeight: 44, paddingHorizontal: 10, gap: 9, borderRadius: 10 },
  group: { marginTop: 10, paddingLeft: 10, gap: 0 },
  groupLabel: { fontSize: 12, fontWeight: '600', letterSpacing: 0.5, textTransform: 'uppercase' },
  count: { fontSize: 12, fontVariant: ['tabular-nums'] },
  footer: { paddingHorizontal: 10, paddingVertical: 6, borderTopWidth: StyleSheet.hairlineWidth },
});

export function Library({ data, bookId, onToday, today, select, navigate, close }: {
  data: Snapshot; bookId?: string; onToday: boolean; today: () => void; select: (id?: string) => void; navigate: (panel: Panel) => void; close: () => void;
}) {
  const { c, t } = useUI();
  const { counts, total } = useNoteCounts(data.notes);
  return <Sheet title="Sputnik" close={close}>
    <View style={[styles.row, { gap: 12, marginBottom: 8 }]}>
      <Image source={require('../assets/icon.png')} accessibilityIgnoresInvertColors
        style={{ width: 40, height: 40, borderRadius: 10 }} />
      <Txt muted>{t('Biblioteka', 'Library')}</Txt>
    </View>
    <View style={{ paddingHorizontal: 10, borderRadius: 10, backgroundColor: onToday ? c.wash : undefined }}>
      <Row icon="home-outline" label={t('Dzisiaj', 'Today')} color={onToday ? c.accent : c.dim} onPress={today} />
    </View>
    <View style={{ paddingHorizontal: 10, borderRadius: 10, backgroundColor: !onToday && !bookId ? c.wash : undefined }}>
      <Row icon="albums-outline" label={t('Wszystkie', 'All notes')} onPress={() => select()}
        end={<Txt muted style={styles.small}>{total}</Txt>} color={!onToday && !bookId ? c.accent : c.dim} />
    </View>
    <Group title={t('Notatniki', 'Notebooks')}>
      {data.books.map(book => <View key={book.id} style={[styles.row, { gap: 0, paddingHorizontal: 10, borderRadius: 10,
        backgroundColor: book.id === bookId ? c.wash : undefined }]}>
        <View style={styles.grow}>
          <Row label={book.name} icon="book" color={book.color} onPress={() => select(book.id)}
            detail={book.readOnly ? t('Tylko odczyt', 'Read only') : undefined}
            end={<Txt muted style={styles.small}>{counts.get(book.id) ?? 0}</Txt>} />
        </View>
        <Action icon={book.connected ? 'sync-circle' : 'share-social-outline'} color={book.connected ? c.accent : c.dim}
          label={`${t('Urządzenia', 'Devices')} · ${book.name}`} size={18} onPress={() => navigate({ kind: 'sync', bookId: book.id })} />
        <Action icon={book.readOnly ? 'ellipsis-horizontal' : 'pencil-outline'}
          label={`${t('Opcje notatnika', 'Notebook options')} · ${book.name}`}
          color={c.dim} size={18} onPress={() => navigate({ kind: 'rename', bookId: book.id })} />
      </View>)}
      <Row icon="add-circle-outline" label={t('Nowy notatnik', 'New notebook')} color={c.accent} onPress={() => navigate({ kind: 'create' })} />
    </Group>
    <Group title={t('Na tym urządzeniu', 'This device')}>
      <Row icon="qr-code-outline" label={t('Dołącz do notatnika', 'Join notebook')} onPress={() => navigate({ kind: 'join' })} />
      <Row icon="settings-outline" label={t('Ustawienia', 'Settings')} onPress={() => navigate({ kind: 'settings' })} />
    </Group>
  </Sheet>;
}

const colors = ['#577ec4', '#e05a42', '#319372', '#e7a336', '#ab76bb', '#d6638b', '#596172'];
export function BookSheet({ book, mutate, close, select, deleted }: {
  book?: Book; mutate: Mutate; close: () => void; select: (id: string) => void; deleted: (id: string) => void;
}) {
  const { t, dark } = useUI();
  const [name, setName] = useState(book?.name ?? '');
  const [color, setColor] = useState(book?.color ?? colors[0]);
  const [busy, setBusy] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const danger = dark ? '#ff9d9a' : '#a3222b';
  async function save() {
    if (busy || book?.readOnly || !name.trim()) return;
    setBusy(true);
    const values = { name: name.trim(), color };
    const data = await mutate(book ? { op: 'renameBook', bookId: book.id, ...values } : { op: 'createBook', ...values });
    setBusy(false);
    if (data?.createdId) select(data.createdId);
    else if (data) close();
  }
  if (book && confirming) return <DeleteBookSheet book={book} mutate={mutate} close={close}
    back={() => setConfirming(false)} deleted={deleted} />;
  return <Sheet title={book ? t('Opcje notatnika', 'Notebook options') : t('Nowy notatnik', 'New notebook')} close={close}>
    {book?.readOnly ? <Txt style={styles.heading}>{book.name}</Txt> : <>
      <Field autoFocus={!book} value={name} placeholder={t('Nazwa notatnika', 'Notebook name')} onChangeText={setName} onSubmitEditing={save} />
      <View style={[styles.row, { gap: 6, justifyContent: 'space-between', flexWrap: 'wrap' }]}>
        {colors.map(item => <Pressable key={item} onPress={() => setColor(item)} accessibilityRole="button" accessibilityLabel={item}
          accessibilityState={{ selected: item === color }} style={[styles.center, { width: 36, height: 36, borderRadius: 18, backgroundColor: item }]}>
          {item === color && <Icon name="checkmark" color="#fff" />}
        </Pressable>)}
      </View>
      <Button label={t('Zapisz', 'Save')} onPress={save} disabled={busy || !name.trim()} solid />
    </>}
    {book && <Row icon="trash-outline" color={danger} label={t('Usuń notatnik…', 'Delete notebook…')}
      disabled={busy} onPress={() => setConfirming(true)} />}
  </Sheet>;
}

function DeleteBookSheet({ book, mutate, close, back, deleted }: {
  book: Book; mutate: Mutate; close: () => void; back: () => void; deleted: (id: string) => void;
}) {
  const { t, dark } = useUI();
  const [confirmation, setConfirmation] = useState('');
  const [pending, setPending] = useState(false);
  const busy = useRef(false);
  const danger = dark ? '#ff9d9a' : '#a3222b';
  const matches = confirmation === book.name;
  const label = t('Usuń notatnik na zawsze', 'Permanently delete notebook');
  const fieldLabel = t('Przepisz dokładnie nazwę notatnika', 'Type the notebook name exactly');

  async function remove() {
    if (busy.current || !matches) return;
    busy.current = true;
    setPending(true);
    try {
      if (await mutate({ op: 'deleteBook', bookId: book.id, confirmation })) deleted(book.id);
    } finally {
      busy.current = false;
      setPending(false);
    }
  }

  return <Sheet title={t('Usunąć notatnik?', 'Delete notebook?')}
    close={() => { if (!busy.current) close(); }} back={() => { if (!busy.current) back(); }}>
    <View style={{ padding: 14, gap: 8, borderRadius: 12, borderWidth: StyleSheet.hairlineWidth,
      borderColor: danger, backgroundColor: danger + '12' }}>
      <View style={styles.row}>
        <Icon name="warning-outline" color={danger} size={20} />
        <Txt style={{ flex: 1, color: danger, fontWeight: '700' }}>
          {t('TEJ OPERACJI NIE MOŻNA COFNĄĆ', 'THIS ACTION CANNOT BE UNDONE')}
        </Txt>
      </View>
      <Txt>{t('Wszystkie notatki (także prywatne), zawartość skrzynki i załączniki zostaną trwale usunięte z tego urządzenia.',
        'All notes (including private notes), inbox items and attachments will be permanently deleted from this device.')}</Txt>
      {book.connected && <Txt>{t('Synchronizacja tego notatnika zakończy się na tym urządzeniu. Kopie na pozostałych urządzeniach pozostaną.',
        'This device will stop syncing this notebook. Copies on other devices will remain.')}</Txt>}
    </View>
    <Txt>{fieldLabel}</Txt>
    <Txt style={{ fontWeight: '700' }}>{book.name}</Txt>
    <Field accessibilityLabel={fieldLabel} value={confirmation} onChangeText={setConfirmation} editable={!pending}
      autoCapitalize="none" autoCorrect={false} spellCheck={false} autoComplete="off" />
    <Button solid icon="trash-outline" label={pending ? t('Usuwanie…', 'Deleting…') : label}
      disabled={pending || !matches} onPress={() => void remove()} style={{ backgroundColor: danger }} />
  </Sheet>;
}

export function NoteMenu({ original, book, note, mutate, close, navigate, open, movable, first, last }: {
  original?: Note; book: Book; note: Note; mutate: Mutate; close: () => void; navigate: (panel: Panel) => void; open: () => void;
  movable: boolean; first: boolean; last: boolean;
}) {
  const { c, t } = useUI();
  const { id, revision } = note;
  const hide = !note.hidden;
  const [busy, setBusy] = useState(false);
  async function run(action: Parameters<Mutate>[0]) {
    if (busy) return;
    setBusy(true);
    const result = await mutate(action);
    setBusy(false);
    if (result) close();
  }
  function protect() {
    if (!book.unlocked) navigate({ kind: 'unlock', bookId: book.id, protect: note });
    else void run({ op: 'protect', id, revision, hidden: hide });
  }
  return <Sheet title={note.title || t('Bez tytułu', 'Untitled')} close={close}>
    {original && [original,note].map((version, index) => <Group key={version.id} title={index ? t('Równoległa edycja','Concurrent edit') : t('Oryginał','Original')}>
      <Txt style={{ fontWeight: '600' }}>{version.emoji} {version.title}</Txt>
      <View style={{ gap: 2 }}>
        {version.body.split('\n').filter(line => !mediaPattern.test(line)).map((line, i) => (
          <Paragraph key={i} compact line={line} />
        ))}
      </View>
      {version.media.map(m => <Txt key={m.id} muted>{m.title}</Txt>)}
      {!book.readOnly && <Button label={index ? t('Zachowaj tę wersję','Keep this version') : t('Zachowaj oryginał','Keep original')}
        disabled={busy} onPress={() => run({op:'resolveConflict',id,revision,originalRevision:original.revision,keepVariant:!!index})} />}
    </Group>)}
    <Row icon="document-text-outline" label={t('Otwórz notatkę', 'Open note')} onPress={open} />
    {!book.readOnly && <>
      {movable && <View style={styles.row}>
        <Button icon="arrow-up" label={t('W górę', 'Move up')} disabled={busy || first} style={styles.grow} active onPress={() => run({ op: 'move', id, direction: -1 })} />
        <Button icon="arrow-down" label={t('W dół', 'Move down')} disabled={busy || last} style={styles.grow} active onPress={() => run({ op: 'move', id, direction: 1 })} />
      </View>}
      <Row icon={hide ? 'lock-closed-outline' : 'lock-open-outline'} disabled={busy}
        label={hide ? t('Ukryj notatkę', 'Hide note') : t('Przenieś do jawnych', 'Make visible')}
        detail={hide ? t('Nie usunie wcześniej udostępnionych kopii.', 'Existing shared copies cannot be recalled.') :
          t('Będzie widoczna także na połączonych urządzeniach.', 'It will also be visible on paired devices.')} onPress={protect} />
      <Row icon="trash-outline" color={c.accent} label={t('Usuń notatkę', 'Delete note')} disabled={busy} onPress={() =>
        Alert.alert(t('Usunąć notatkę?', 'Delete note?'), t('Tej operacji nie można cofnąć.', 'This cannot be undone.'), [
          { text: t('Anuluj', 'Cancel'), style: 'cancel' },
          { text: t('Usuń', 'Delete'), style: 'destructive', onPress: () => run({ op: 'deleteNote', id, revision }) },
        ])} />
    </>}
  </Sheet>;
}

export function SettingsSheet({ mutate, close }: { mutate: Mutate; close: () => void }) {
  const { c, family, dark, language, theme, sleepDays, audioCleanupDays = 0, audioCleanupMinMb = 5, t } = useUI();
  const [busy, setBusy] = useState(false);
  const [choosingTheme, setChoosingTheme] = useState(false);
  async function update(changes: Partial<Settings>) {
    if (busy) return;
    setBusy(true);
    try {
      await mutate({
        op: 'settings',
        language,
        theme,
        sleepDays,
        audioCleanupDays,
        audioCleanupMinMb,
        ...changes,
      });
    } finally {
      setBusy(false);
    }
  }
  async function backup(importing: boolean) {
    if (busy) return;
    setBusy(true);
    try {
      if (importing) {
        const json = await pickBackup();
        if (json !== undefined) {
          const result = await mutate({ op: 'import', json });
          if (result) Alert.alert(t('Dodano notatniki z kopii', 'Notebooks added from backup'));
        }
      } else {
        const { json } = await execute({ op: 'export' });
        await shareBackup(json);
      }
    } catch {
      Alert.alert(t('Błąd pliku', 'File error'), t('Sprawdź dostęp do pliku i wolne miejsce. Spróbuj ponownie.', 'Check file permissions and free space, then retry.'));
    } finally {
      setBusy(false);
    }
  }
  if (choosingTheme) return <ThemeGallery back={() => setChoosingTheme(false)} close={close} busy={busy}
    choose={next => { if (next !== theme) void update({ theme: next }); }} />;
  const variant = dark ? t('Ciemny', 'Dark') : t('Jasny', 'Light');
  return <Sheet title={t('Ustawienia', 'Settings')} close={close}>
    <View style={{ backgroundColor: c.wash, borderRadius: 14, paddingHorizontal: 12 }}>
      <Row icon="color-palette-outline" label={t('Motywy', 'Themes')} color={c.accent}
        detail={`${t(family.pl, family.en)} · ${variant}`} onPress={() => setChoosingTheme(true)} />
    </View>
    <Group title={t('Język', 'Language')}>
      <Segments<Settings['language']> items={[['pl', 'Polski'], ['en', 'English']]} value={language} onChange={language => update({ language })} />
    </Group>
    <Group title={t('Usypiaj media po (dni)', 'Sleep media after (days)')}>
      <Segments<Settings['sleepDays']> items={[[0, t('Nie', 'Off')], [7, '7'], [14, '14'], [30, '30'], [90, '90']]}
        value={sleepDays} onChange={sleepDays => update({ sleepDays })} />
      <Txt muted style={styles.small}>{t('Nieaktywne notatki z mediami są kompresowane lokalnie bez utraty jakości. Dotknięcie przywraca podgląd.', 'Inactive notes containing media are compressed locally without losing quality. Tap to restore the preview.')}</Txt>
    </Group>
    <Group title={t('Zamieniaj duże głosówki na tekst po (dni)', 'Convert large voice notes to text after (days)')}>
      <Segments<NonNullable<Settings['audioCleanupDays']>>
        items={[[0, t('Nie', 'Off')], [7, '7'], [14, '14'], [30, '30'], [90, '90']]}
        value={audioCleanupDays}
        onChange={next => update({ audioCleanupDays: next })}
      />
      {audioCleanupDays > 0 && (
        <View style={{ marginTop: 6, gap: 4 }}>
          <Txt muted style={{ fontSize: 12, fontWeight: '600' }}>
            {t('Minimalny rozmiar nagrania', 'Minimum audio size')}
          </Txt>
          <Segments<NonNullable<Settings['audioCleanupMinMb']>>
            items={[[0, t('Wszystkie', 'All')], [1, '1 MB'], [2, '2 MB'], [5, '5 MB'], [10, '10 MB']]}
            value={audioCleanupMinMb}
            onChange={next => update({ audioCleanupMinMb: next })}
          />
        </View>
      )}
      <Txt muted style={styles.small}>
        {t(
          'Automatycznie zamienia stare głosówki z gotową transkrypcją na zwijany blok tekstu, zwalniając miejsce. Nagrania bez transkrypcji lub oznaczone „Zachowaj” nigdy nie są usuwane.',
          'Automatically converts older transcribed voice notes into collapsible text blocks to free space. Recordings without a transcript or marked “Keep” are never removed.',
        )}
      </Txt>
    </Group>
    <Group title={t('Kopia zapasowa', 'Backup')}>
      <Row icon="share-outline" label={t('Eksportuj JSON', 'Export JSON')} disabled={busy} onPress={() => backup(false)} />
      <Row icon="download-outline" label={t('Importuj JSON', 'Import JSON')} disabled={busy} onPress={() => backup(true)} />
      <Txt muted style={styles.small}>{t('Kopia zawiera wszystkie notatniki i media. Tylko prywatne notatki są zaszyfrowane. Import dodaje notatniki bez zastępowania obecnych.', 'The backup contains all notebooks and media. Only private notes are encrypted. Import adds notebooks without replacing existing ones.')}</Txt>
    </Group>
  </Sheet>;
}
