import { StatusBar } from 'expo-status-bar';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, FlatList, Keyboard, Pressable, StyleSheet, View } from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { AiChat } from './src/AiChat';
import { stopAiGeneration, unloadAiModel } from './src/aiRuntime';
import { Playback } from './src/Audio';
import { Calendar } from './src/Calendar';
import { DevicesSheet, JoinSheet, UnlockSheet } from './src/Devices';
import { Editor, type Session } from './src/Editor';
import { BookSheet, Library, NoteMenu, SettingsSheet, type Panel } from './src/Library';
import { SheetPreview, Story } from './src/Media';
import { mediaBytes, notesIn, saveCommand, type Media, type Note, type Snapshot } from './src/model';
import { Preview } from './src/NoteView';
import { PdfViewer } from './src/PdfViewer';
import { releasePiper } from './src/piperRuntime';
import { Search } from './src/Search';
import { toggleTask } from './src/text';
import {
  Action, Button, Icon, Preferences, ReducedMotion, Reveal, Row, Sheet, Txt, defaults, styles, useMotionPreference, useUI, type IconName,
} from './src/ui';
import { useCore } from './src/useCore';
import { enqueueLazyVoiceNotes, onWhisperTranscript, releaseWhisper } from './src/whisperRuntime';

export default function App() {
  const reduced = useMotionPreference();
  const [session, setSession] = useState<Session>();
  const [searching, search] = useState(false);
  const [panel, navigate] = useState<Panel>();
  const [story, setStory] = useState<{ album: Media; start: number }>();
  const [active, select] = useState<string>();
  const playback = useMemo(() => ({ active, select }), [active]);
  const privateDraft = useRef<Session | undefined>(undefined);
  const core = useCore(() => {
    Keyboard.dismiss();
    select(undefined);
    search(false);
    navigate(undefined);
    setStory(undefined);
    stopAiGeneration();
    void unloadAiModel();
    void releasePiper();
    void releaseWhisper();
    if (session?.original?.hidden) {
      // Never persist plaintext drafts. Reopen only after a fresh unlock.
      if (session.draft !== session.original) privateDraft.current = session;
      setSession(undefined);
    }
  }, session?.draft.bookId);
  const { data, failed, covered, touch, lock } = core;
  const settings = data?.settings ?? defaults;
  const en = settings.language === 'en';
  const dark = settings.theme === 'dark';
  const paper = dark ? '#19191b' : settings.theme === 'rose' ? '#fff9fc' : '#fff';
  const open = (target?: Session) => {
    select(undefined);
    navigate(undefined);
    setSession(target);
  };
  const acknowledge = useCallback((sent: Session, remote: Note) => setSession(current => {
    if (!current || !sent.original || current.original !== sent.original) return current;
    if (current.draft === sent.draft) return { ...current, original: remote, draft: remote };
    // A newer keystroke is still local. Rebase it from the submitted text on the next save.
    const base = { ...sent.original, ...sent.draft, id: remote.id };
    return { ...current, original: base, draft: { ...current.draft, id: remote.id } };
  }), []);
  const close = () => navigate(undefined);
  return <SafeAreaProvider>
    <Preferences.Provider value={settings}>
      <ReducedMotion.Provider value={reduced}>
        <Playback.Provider value={playback}>
          <View style={[styles.grow, { backgroundColor: paper }]} onTouchStart={touch} onTouchMove={touch}>
            <StatusBar style={story || dark ? 'light' : 'dark'} />
            {failed ? <SafeAreaView style={[styles.grow, styles.center, styles.pad]}>
              <Txt style={styles.heading}>{en ? 'Cannot open Notatnik' : 'Nie można otworzyć Notatnika'}</Txt>
              <Txt muted style={[styles.pad, { textAlign: 'center' }]}>{en ? 'Use a native app build and check free storage.' : 'Użyj natywnej wersji aplikacji i sprawdź wolne miejsce.'}</Txt>
              <Button label={en ? 'Try again' : 'Spróbuj ponownie'} onPress={lock} solid />
            </SafeAreaView> : !data ? <ActivityIndicator style={styles.grow} /> : <>
              <Workspace data={data} core={core} panel={panel} close={close} navigate={next => {
                select(undefined);
                navigate(next);
              }} searching={searching} search={value => { select(undefined); search(value); }}
                session={session} acknowledge={acknowledge} change={updated => { touch(); setSession(updated); }} edit={open} resume={note => {
                  const pending = privateDraft.current;
                  if (note.hidden && pending?.draft.id === note.id && pending.draft.bookId === note.bookId) {
                    privateDraft.current = undefined;
                    return pending;
                  }
                }}
                showStory={(album, start) => { select(undefined); setStory({ album, start }); }} />
              {story?.album.kind === 'sheet'
                ? <SheetPreview sheet={story.album} close={() => setStory(undefined)} />
                : story?.album.kind === 'pdf'
                  ? <PdfViewer pdf={story.album} initialPage={story.start + 1} close={() => setStory(undefined)} />
                  : story && <Story album={story.album} start={story.start} close={() => setStory(undefined)} />}
            </>}
            {covered && <View accessibilityViewIsModal style={[StyleSheet.absoluteFill, styles.center, { backgroundColor: paper }]}>
              <Icon name="lock-closed-outline" size={42} />
            </View>}
          </View>
        </Playback.Provider>
      </ReducedMotion.Provider>
    </Preferences.Provider>
  </SafeAreaProvider>;
}

type WorkspaceProps = {
  data: Snapshot;
  core: ReturnType<typeof useCore>;
  panel?: Panel;
  close: () => void;
  navigate: (panel: Panel) => void;
  searching: boolean;
  search: (value: boolean) => void;
  session?: Session;
  acknowledge: (sent: Session, remote: Note) => void;
  change: (session: Session) => void;
  edit: (session?: Session) => void;
  resume: (note: Note) => Session | undefined;
  showStory: (album: Media, index: number) => void;
};

function Workspace({ data, core, panel, close, navigate, searching, search, session, acknowledge, change, edit, resume, showStory }: WorkspaceProps) {
  const { t, c, language } = useUI();
  const [selected, setSelected] = useState<string | null>(null);
  const [mode, setMode] = useState<'notes' | 'calendar' | 'assistant'>('notes');
  const [refreshing, setRefreshing] = useState(false);
  const list = useRef<FlatList<Note>>(null);
  const { mutate, lock, syncErrors } = core;
  const { books, notes } = data;
  const calendar = mode === 'calendar';
  const assistant = mode === 'assistant';
  const book = selected === null ? books[0] : books.find(b => b.id === selected);
  const shown = useMemo(() => notesIn(notes, book?.id), [notes, book?.id]);
  const writable = books.filter(b => !b.readOnly);
  const section = assistant
    ? t('Asystent', 'Assistant')
    : calendar
      ? t('Kalendarz', 'Calendar')
      : book?.name ?? t('Wszystkie', 'All notes');
  const panelBook = panel && 'bookId' in panel ? books.find(b => b.id === panel.bookId) : undefined;
  const menuNote = panel?.kind === 'note' ? notes.find(n => n.id === panel.id) : undefined;
  const noteBook = books.find(b => b.id === menuNote?.bookId);
  const editingBook = books.find(b => b.id === session?.draft.bookId);
  const anyUnlocked = books.some(b => b.unlocked);
  const locked = !book || calendar || assistant ? !anyUnlocked : !book.unlocked;
  const before = useMemo(() => notes.reduce((size, note) => note.bookId === editingBook?.id && note.id !== session?.draft.id
    ? size + mediaBytes(note.media) : size, 0), [notes, editingBook?.id, session?.draft.id]);

  // Lazy background Whisper transcription for un-transcribed voice notes (once model cached)
  useEffect(() => {
    const writableIds = new Set(books.filter(b => !b.readOnly).map(b => b.id));
    void enqueueLazyVoiceNotes(notes, writableIds, language);
  }, [notes, books, language]);

  useEffect(() => {
    return onWhisperTranscript(() => {
      void mutate({ op: 'snapshot' });
    });
  }, [mutate]);

  function select(id?: string) {
    close();
    setSelected(id ?? '');
    setMode('notes');
  }
  function open(note: Note, line?: number, column?: number) {
    edit(resume(note) ?? { draft: note, original: note, line, column });
  }
  function create(bookId: string) {
    edit({ draft: { bookId, title: '', body: '', emoji: '', media: [] } });
  }
  function add() {
    if (book && !calendar && !assistant && !book.readOnly) create(book.id);
    else if (writable.length === 1) create(writable[0].id);
    else navigate({ kind: writable.length ? 'destination' : 'create' });
  }
  async function refresh() {
    setRefreshing(true);
    try {
      await mutate(book?.connected ? { op: 'sync', bookId: book.id } : { op: 'snapshot' });
    } finally {
      setRefreshing(false);
    }
  }
  return <>
    <SafeAreaView style={styles.grow} accessibilityElementsHidden={!!(session || searching || panel)} importantForAccessibility={session || searching || panel ? 'no-hide-descendants' : 'auto'}>
      <View style={[styles.pane, styles.grow]}>
        <View style={[styles.row, { paddingHorizontal: 14, paddingTop: 6, gap: 2 }]}>
          <Button label={t('Biblioteka', 'Library')} icon="library-outline" onPress={() => navigate({ kind: 'library' })} />
          <View style={styles.grow} />
          {book && !calendar && !assistant && <Action icon={book.connected ? 'sync-circle-outline' : 'share-social-outline'}
            color={book.connected ? c.accent : c.dim} label={t('Urządzenia', 'Devices')} onPress={() => navigate({ kind: 'sync', bookId: book.id })} />}
          {(!locked || (book && !calendar && !assistant && (!book.readOnly || book.protected))) && <Action
            icon={locked ? 'lock-closed-outline' : 'lock-open'} color={locked ? c.dim : c.accent}
            label={locked ? t('Odblokuj prywatne', 'Unlock private notes') : t('Zablokuj prywatne', 'Lock private notes')}
            onPress={() => { if (!locked) lock(); else if (book) navigate({ kind: 'unlock', bookId: book.id }); }} />}
        </View>
        {!assistant && (
          <View style={[styles.row, { paddingHorizontal: 22, paddingTop: 8, paddingBottom: 10 }]}>
            {!calendar && book && <View style={{ width: 6, height: 29, borderRadius: 3, backgroundColor: book.color }} />}
            <Txt numberOfLines={2} style={[styles.title, styles.grow]}>{section}</Txt>
            {book?.readOnly && !calendar && <Txt muted style={styles.small}>{t('Tylko odczyt', 'Read only')}</Txt>}
          </View>
        )}
        {book && syncErrors.includes(book.id) && !calendar && !assistant && <Button icon="sync-outline" active
          label={t('Brak połączenia · ponów', 'Offline · retry')} onPress={refresh} disabled={refreshing} style={{ marginHorizontal: 20 }} />}
        {assistant ? (
          <Reveal style={{ flex: 1 }}>
            <AiChat
              notes={notes}
              book={book}
              openNote={open}
              showStory={showStory}
              onMutated={async () => { await mutate({ op: 'snapshot' }); }}
            />
          </Reveal>
        ) : calendar ? <Reveal style={{ flex: 1 }}><Calendar notes={notes} open={open} /></Reveal>
          : <Reveal key={book?.id ?? 'all'} style={{ flex: 1 }}>
            <FlatList ref={list} data={shown} keyExtractor={note => note.id} contentContainerStyle={{ paddingHorizontal: 22, flexGrow: 1, paddingBottom: 24 }}
              refreshing={refreshing} onRefresh={refresh} initialNumToRender={5} maxToRenderPerBatch={4} windowSize={5}
              ListEmptyComponent={<View style={[styles.grow, styles.center, { gap: 16, paddingVertical: 44 }]}>
                <View style={[styles.center, { width: 80, height: 80, backgroundColor: c.tint, borderRadius: 26, transform: [{ rotate: '-6deg' }] }]}>
                  <Icon name="reader-outline" color={c.accent} size={40} />
                </View>
                <Txt style={styles.heading}>{t('Tu pojawią się notatki', 'Your notes will appear here')}</Txt>
                {!book?.readOnly && <Button label={t('Napisz pierwszą notatkę', 'Write your first note')} icon="create-outline" onPress={add} />}
              </View>}
              renderItem={({ item }) => {
                const owner = book ?? books.find(b => b.id === item.bookId);
                return owner ? <Preview note={item} book={owner} showBook={!book} open={() => open(item)}
                  menu={() => navigate({ kind: 'note', id: item.id })} showStory={showStory}
                  toggle={index => void mutate(saveCommand({ ...item, body: toggleTask(item.body, index) }))} /> : null;
              }} />
          </Reveal>}
        <View style={[styles.row, { paddingHorizontal: 14, paddingVertical: 8, justifyContent: 'space-between', borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line }]}>
          <Tab label={t('Notatki', 'Notes')} icon="reader-outline" active={mode === 'notes'} onPress={() => mode !== 'notes' ? setMode('notes') : list.current?.scrollToOffset({ offset: 0 })} />
          <Tab label={t('Kalendarz', 'Calendar')} icon="calendar-outline" active={calendar} onPress={() => setMode('calendar')} />
          <Tab label={t('Asystent', 'Assistant')} icon="sparkles-outline" active={assistant} onPress={() => setMode('assistant')} />
          <Tab label={t('Szukaj', 'Search')} icon="search-outline" onPress={() => search(true)} />
          <Action icon="add" size={28} label={t('Nowa notatka', 'New note')} color="#fff" onPress={add} style={{ width: 46, height: 46, borderRadius: 16, backgroundColor: c.button }} />
        </View>
      </View>
    </SafeAreaView>
    {searching && <Search data={data} book={calendar ? undefined : book} open={open} close={() => search(false)} />}
    {session && editingBook && (!session.original?.hidden || editingBook.unlocked) && <Editor remote={notes.find(n=>n.conflictOf===session.draft.id && n.revision===session.original?.revision) ?? notes.find(n=>n.id===session.draft.id)} acknowledge={acknowledge} session={session} book={editingBook} otherBytes={before} change={draft => change({ ...session, draft })}
      mutate={mutate} showStory={showStory} close={createdId => {
        edit(undefined);
        if (createdId && !calendar && book?.id === editingBook.id) requestAnimationFrame(() => list.current?.scrollToEnd({ animated: true }));
      }} />}
    {panel?.kind === 'library' && <Library data={data} bookId={book?.id} select={select} close={close} navigate={navigate} />}
    {panel?.kind === 'settings' && <SettingsSheet mutate={mutate} close={close} />}
    {panel?.kind === 'join' && <JoinSheet mutate={mutate} close={close} select={select} />}
    {panel?.kind === 'sync' && panelBook && <DevicesSheet book={panelBook} mutate={mutate} close={close} />}
    {panel?.kind === 'unlock' && panelBook && <UnlockSheet book={panelBook} protect={panel.protect} mutate={mutate} close={close} />}
    {(panel?.kind === 'create' || panel?.kind === 'rename') && <BookSheet book={panelBook} mutate={mutate} close={close} select={select} />}
    {panel?.kind === 'destination' && <Sheet title={t('Wybierz notatnik', 'Choose notebook')} close={close}>
      {writable.map(b => <Row key={b.id} icon="book" color={b.color} label={b.name} onPress={() => create(b.id)} />)}
    </Sheet>}
    {menuNote && noteBook && <NoteMenu original={data.notes.find(n => n.id === menuNote.conflictOf)} note={menuNote} book={noteBook} mutate={mutate} navigate={navigate} open={() => open(menuNote)}
      close={close} movable={!!book} first={shown[0]?.id === menuNote.id} last={shown[shown.length - 1]?.id === menuNote.id} />}
  </>;
}

function Tab({ icon, label, active, onPress }: { icon: IconName; label: string; active?: boolean; onPress: () => void }) {
  const { c } = useUI();
  const color = active ? c.accent : c.dim;
  return <Pressable onPress={onPress} accessibilityRole="tab" accessibilityState={{ selected: active }} style={[styles.center, { minHeight: 50, minWidth: 52, gap: 3 }]}>
    <Icon name={icon} color={color} size={23} />
    <Txt style={{ color, fontSize: 12, fontWeight: '500' }}>{label}</Txt>
  </Pressable>;
}
