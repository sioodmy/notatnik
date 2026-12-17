import { LinearGradient } from 'expo-linear-gradient';
import { StatusBar } from 'expo-status-bar';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, FlatList, Keyboard, Pressable, StyleSheet, View } from 'react-native';
import { KeyboardProvider } from 'react-native-keyboard-controller';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { Playback } from './src/Audio';
import { Calendar } from './src/Calendar';
import { DevicesSheet, JoinSheet } from './src/Devices';
import { UnlockSheet } from './src/Unlock';
import { VaultAction } from './src/Privacy';
import { Editor, type Session } from './src/Editor';
import { clearFeedMemory } from './src/feeds';
import { BookSheet, Library, LibrarySidebar, NoteMenu, SettingsSheet, type LibraryMode, type Panel } from './src/Library';
import { SheetPreview, Story } from './src/Media';
import { mediaBytes, notesIn, saveCommand, type Media, type Note, type Snapshot } from './src/model';
import { Preview } from './src/NoteView';
import { VariableHistory } from './src/VariableView';
import { PdfViewer } from './src/PdfViewer';
import { Search, type SearchAnchor } from './src/Search';
import { Today } from './src/Today';
import { Inbox } from './src/Inbox';
import { QuickCaptureProvider } from './src/QuickCapture';
import { toggleTask } from './src/text';
import { appearance } from './src/themes';
import {
  Action, Button, Icon, Preferences, ReducedMotion, Reveal, Row, Sheet, Txt, defaults, dockClearance, pageInset, styles, useBack, useInterfaceFonts, useIPadLayout, useMotionPreference, useUI, type IconName,
} from './src/ui';
import { useCore } from './src/useCore';
import { enqueueLazyVoiceNotes, onWhisperTranscript, releaseWhisper } from './src/whisperRuntime';

export default function App() {
  const reduced = useMotionPreference();
  const fontsReady = useInterfaceFonts();
  const [session, setSession] = useState<Session>();
  const [searching, search] = useState(false);
  const [panel, navigate] = useState<Panel>();
  const [story, setStory] = useState<{ album: Media; start: number }>();
  const [active, select] = useState<string>();
  const playback = useMemo(() => ({ active, select }), [active]);
  const privateDraft = useRef<Session | undefined>(undefined);
  const core = useCore(() => {
    Keyboard.dismiss();
    clearFeedMemory();
    select(undefined);
    search(false);
    navigate(undefined);
    setStory(undefined);
    void releaseWhisper();
    if (session?.original?.hidden) {
      // Never persist plaintext drafts. Reopen only after a fresh unlock.
      if (session.draft !== session.original) privateDraft.current = session;
      setSession(undefined);
    }
  }, session?.draft.bookId);
  const { data, previewTheme, failed, covered, touch, lock } = core;
  useEffect(() => {
    const pending = privateDraft.current;
    if (pending && data && !data.books.some(book => book.id === pending.draft.bookId)) privateDraft.current = undefined;
  }, [data?.books]);
  const savedSettings = data?.settings ?? defaults;
  const settings = previewTheme ? { ...savedSettings, theme: previewTheme } : savedSettings;
  const en = settings.language === 'en';
  const { palette: { paper }, dark } = appearance(settings.theme);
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
          <KeyboardProvider navigationBarTranslucent statusBarTranslucent preserveEdgeToEdge preload={false}>
            <View style={[styles.grow, { backgroundColor: paper }]} onTouchStart={touch} onTouchMove={touch}>
              <StatusBar style={story || dark ? 'light' : 'dark'} />
              {failed ? <SafeAreaView style={[styles.grow, styles.center, styles.pad]}>
                <Txt style={styles.heading}>{en ? 'Cannot open Sputnik' : 'Nie można otworzyć Sputnika'}</Txt>
                <Txt muted style={[styles.pad, { textAlign: 'center' }]}>{en ? 'Use a native app build and check free storage.' : 'Użyj natywnej wersji aplikacji i sprawdź wolne miejsce.'}</Txt>
                <Button label={en ? 'Try again' : 'Spróbuj ponownie'} onPress={lock} solid />
              </SafeAreaView> : !data || !fontsReady ? <ActivityIndicator style={styles.grow} /> : <>
                <QuickCaptureProvider persist={core.captureQuickNote}>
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
                </QuickCaptureProvider>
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
          </KeyboardProvider>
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
  const { expanded, usableWidth } = useIPadLayout();
  const [selected, setSelected] = useState<string | null>(null);
  const [mode, setMode] = useState<LibraryMode>('today');
  const inboxOrigin = useRef({ mode, selected });
  const [sidebarCollapsed, collapseSidebar] = useState(false);
  const [contentBlocked, setContentBlocked] = useState(false);
  const [anchor, setAnchor] = useState<SearchAnchor>();
  const [refreshing, setRefreshing] = useState(false);
  const [variable, setVariable] = useState<{ bookId: string; names: string[] }>();
  const list = useRef<FlatList<Note>>(null);
  const { mutate, lock, syncErrors } = core;
  const { books } = data;
  const booksById = useMemo(() => new Map(books.map(book => [book.id, book])), [books]);
  const notes = useMemo(() => data.notes.filter(note => !note.inbox), [data.notes]);
  const linkedNotes = useMemo(() => new Map(notes.map(note => [note.id, note])), [notes]);
  const entries = useMemo(() => data.notes.filter(note => note.inbox), [data.notes]);
  const variableBook = variable && data.variables?.[variable.bookId];
  useEffect(() => { if (!variableBook) setVariable(undefined); }, [variableBook]);
  const calendar = mode === 'calendar';
  const home = mode === 'today';
  const inbox = mode === 'inbox';
  const book = selected === null ? books[0] : books.find(b => b.id === selected);
  const shown = useMemo(() => notesIn(notes, book?.id), [notes, book?.id]);
  const writable = books.filter(b => !b.readOnly);
  const section = calendar
    ? t('Kalendarz', 'Calendar')
    : inbox ? t('Skrzynka', 'Inbox') : book?.name ?? t('Wszystkie', 'All notes');
  const panelBook = panel && 'bookId' in panel ? books.find(b => b.id === panel.bookId) : undefined;
  const menuNote = panel?.kind === 'note' ? linkedNotes.get(panel.id) : undefined;
  const noteBook = books.find(b => b.id === menuNote?.bookId);
  const editingBook = books.find(b => b.id === session?.draft.bookId);
  const anyUnlocked = books.some(b => b.unlocked);
  const locked = !book || calendar ? !anyUnlocked : !book.unlocked;
  const sidebarVisible = expanded && !sidebarCollapsed;
  const sidebarWidth = usableWidth >= 1000 ? 240 : 212;
  const paneWidth = Math.min(usableWidth - (sidebarVisible ? sidebarWidth : 0), expanded ? tabletPaneMaxWidth : 760);
  const splitPane = expanded && paneWidth >= 700;
  const hasOverlay = !!(session || searching || panel || variableBook);
  useBack(inbox && !hasOverlay && !contentBlocked ? leaveInbox : undefined);
  const libraryLabel = expanded
    ? sidebarVisible ? t('Ukryj pasek boczny', 'Hide sidebar') : t('Pokaż pasek boczny', 'Show sidebar')
    : t('Biblioteka', 'Library');
  const before = useMemo(() => data.notes.reduce((size, note) => note.bookId === editingBook?.id && note.id !== session?.draft.id
    ? size + mediaBytes(note.media) : size, 0), [data.notes, editingBook?.id, session?.draft.id]);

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
    Keyboard.dismiss();
    close();
    setSelected(id ?? '');
    setMode('notes');
  }
  function openInbox(bookId: string) {
    inboxOrigin.current = { mode, selected };
    Keyboard.dismiss();
    close();
    setSelected(bookId);
    setMode('inbox');
  }
  function leaveInbox() {
    Keyboard.dismiss();
    setSelected(inboxOrigin.current.selected);
    setMode(inboxOrigin.current.mode);
  }
  function deletedBook(id: string) {
    if (book?.id === id || selected === id) select();
    else close();
  }
  function showToday() {
    Keyboard.dismiss();
    close();
    setMode('today');
  }
  function showCalendar() {
    Keyboard.dismiss();
    close();
    setMode('calendar');
  }
  function openLibrary() {
    if (expanded) collapseSidebar(current => !current);
    else navigate({ kind: 'library' });
  }
  function launchSearch(origin?: SearchAnchor) {
    setAnchor(expanded ? undefined : origin);
    search(true);
  }
  function dismissSearch() {
    search(false);
    setAnchor(undefined);
  }
  function open(note: Note, line?: number, column?: number, variableColumn?: number) {
    const resumed = resume(note);
    edit({ ...(resumed ?? { draft: note, original: note }), line, column, variableColumn });
  }
  function create(bookId: string) {
    edit({ draft: { bookId, title: '', body: '', emoji: '', media: [] } });
  }
  function add() {
    if (book && !calendar && !book.readOnly) create(book.id);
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
    <SafeAreaView edges={['left', 'right']} style={workspaceStyles.layout}
      accessibilityElementsHidden={hasOverlay} importantForAccessibility={hasOverlay ? 'no-hide-descendants' : 'auto'}>
      {sidebarVisible && <LibrarySidebar data={data} width={sidebarWidth} bookId={book?.id} mode={mode}
        today={showToday} calendar={showCalendar} select={select} blocked={contentBlocked}
        navigate={next => { Keyboard.dismiss(); navigate(next); }} />}
      <SafeAreaView edges={['top', 'bottom']} style={[styles.grow, workspaceStyles.main]}>
        <View style={[styles.grow, styles.pane, expanded && { maxWidth: tabletPaneMaxWidth }]}>
          {home ? <Today data={data} notes={notes} mutate={mutate}
            library={openLibrary} libraryLabel={libraryLabel} search={launchSearch} inbox={target => openInbox(target.id)}
            calendar={showCalendar} open={open} paneWidth={paneWidth} expanded={expanded} split={splitPane} onNavigationBlocked={setContentBlocked} /> : <>
            <View style={[styles.top, expanded && [workspaceStyles.toolbar, { borderColor: c.line }]]}>
              {inbox && !expanded
                ? <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={leaveInbox} />
                : <Action icon="sidebar" label={libraryLabel} onPress={openLibrary} size={24} />}
              {inbox ? <View style={[styles.grow, { justifyContent: 'center' }]}>
                <Txt numberOfLines={1} accessibilityRole="header" style={styles.heading}>{section}</Txt>
                <Txt muted numberOfLines={1} style={{ fontSize: 12 }}>{book?.name}</Txt>
              </View> : calendar || expanded ? <Txt numberOfLines={1} accessibilityRole="header" style={[styles.heading, styles.grow]}>{section}</Txt> :
                <Pressable accessibilityRole="button" onPress={openLibrary}
                  style={[styles.row, styles.grow, { gap: 6, minHeight: 44 }]}>
                  <Txt numberOfLines={1} style={[styles.heading, { flexShrink: 1 }]}>{section}</Txt>
                  <Icon name="chevron-down" color={c.dim} size={13} />
                </Pressable>}
              {book && !calendar && !inbox && <Action icon="file-tray-outline" color={entries.some(n => n.bookId === book.id) ? c.accent : c.dim}
                label={t('Skrzynka', 'Inbox')} onPress={() => openInbox(book.id)} />}
              {inbox && <Action icon="albums-outline" label={t('Pokaż notatki', 'Show notes')} onPress={() => setMode('notes')} />}
              {!inbox && (!locked || (book && !calendar && (!book.readOnly || book.protected))) && <VaultAction
                open={!locked}
                onPress={() => { if (!locked) lock(); else if (book) navigate({ kind: 'unlock', bookId: book.id }); }} />}
              {book && !calendar && !inbox && <Action icon="people-outline"
                color={book.connected ? c.accent : c.ink} label={t('Synchronizacja', 'Sync')} onPress={() => navigate({ kind: 'sync', bookId: book.id })} />}
              {expanded && book && !calendar && !inbox && <Action icon={book.readOnly ? 'ellipsis-horizontal' : 'pencil-outline'} color={c.dim}
                label={t('Opcje notatnika', 'Notebook options')} onPress={() => navigate({ kind: 'rename', bookId: book.id })} />}
              {expanded && <Action icon="search-outline" label={t('Szukaj', 'Search')} onPress={() => launchSearch()} />}
              {(calendar || (expanded && !inbox)) && (expanded && paneWidth >= 660
                ? <Button solid icon="create-outline" label={t('Nowa notatka', 'New note')} onPress={add} style={{ borderRadius: 12, marginLeft: 6 }} />
                : <Action icon="create-outline" active={expanded} label={t('Nowa notatka', 'New note')} onPress={add} />)}
            </View>
            {book?.readOnly && !calendar && <Txt muted style={[styles.small, { paddingHorizontal: pageInset }]}>{t('Tylko odczyt', 'Read only')}</Txt>}
            {book && syncErrors.includes(book.id) && !calendar && !inbox && <Button icon="sync-outline" active
              label={t('Brak połączenia · ponów', 'Offline · retry')} onPress={refresh} disabled={refreshing} style={{ marginHorizontal: 20 }} />}
            {inbox && book ? <Inbox key={book.id} book={book} books={books} entries={entries} notes={notes} mutate={mutate} onNavigationBlocked={setContentBlocked} />
              : calendar ? <Reveal style={styles.grow}><Calendar notes={notes} open={open} expanded={expanded} split={splitPane} /></Reveal>
              : <Reveal key={book?.id ?? 'all'} style={expanded ? workspaceStyles.noteFeed : styles.grow}>
                <FlatList ref={list} data={shown} keyExtractor={note => note.id} contentContainerStyle={{ paddingHorizontal: pageInset, flexGrow: 1, paddingBottom: expanded ? 28 : dockClearance }}
                  refreshing={refreshing} onRefresh={refresh} initialNumToRender={5} maxToRenderPerBatch={4} windowSize={5}
                  ListEmptyComponent={<View style={[styles.center, { paddingVertical: 58 }]}>
                    <Txt muted>{t('Tutaj jest jeszcze pusto.', 'No notes here yet.')}</Txt>
                    {!book?.readOnly && <Button label={t('Napisz pierwszą notatkę', 'Write your first note')} onPress={add} />}
                  </View>}
                  renderItem={({ item, index }) => {
                    const owner = book ?? booksById.get(item.bookId);
                    return owner ? <Preview note={item} book={owner} linkedNotes={linkedNotes} openLinkedNote={open}
                      variables={data.variables?.[owner.id]?.notes[item.id]}
                      onVariable={names => setVariable({ bookId: owner.id, names })} first={index === 0} showBook={!book} open={() => open(item)}
                      menu={() => navigate({ kind: 'note', id: item.id })} showStory={showStory}
                      toggle={index => void mutate(saveCommand({ ...item, body: toggleTask(item.body, index) }))}
                      onConvertAudioToText={(media, plain) => void mutate({ op: 'convertAudioToText', noteId: item.id, mediaId: media.id, plain })}
                      onSetAudioPolicy={(media, policy) => void mutate({ op: 'setAudioPolicy', noteId: item.id, mediaId: media.id, policy })} /> : null;
                  }} />
              </Reveal>}
            {!expanded && !inbox && <View pointerEvents="box-none" style={[styles.row, { position: 'absolute', left: 0, right: 0, bottom: 0, paddingHorizontal: 22, paddingTop: 24, paddingBottom: 12, justifyContent: 'center', gap: 12 }]}>
              <LinearGradient pointerEvents="none" colors={[`${c.paper}00`, c.paper]} locations={[0, 0.62]} style={StyleSheet.absoluteFill} />
              <View style={[styles.row, styles.capsule, { gap: 0, flex: calendar ? 1 : undefined, flexShrink: 1, borderColor: c.line, backgroundColor: c.sheet }]}>
                <DockButton fill={calendar} label={t('Szukaj', 'Search')} icon="search-outline" onPress={() => launchSearch()} />
                <View style={{ width: StyleSheet.hairlineWidth, height: 20, backgroundColor: c.line }} />
                <DockButton fill={calendar} label={calendar ? t('Notatki', 'Notes') : t('Kalendarz', 'Calendar')}
                  icon={calendar ? 'albums-outline' : 'calendar-clear-outline'} onPress={() => setMode(calendar ? 'notes' : 'calendar')} />
              </View>
              {!calendar && <Action icon="create-outline" size={25} label={t('Nowa notatka', 'New note')} color={c.onButton} onPress={add}
                style={{ ...styles.capsule, marginLeft: 'auto', width: 54, height: 54, borderColor: c.line, backgroundColor: c.button }} />}
            </View>}
          </>}
        </View>
      </SafeAreaView>
    </SafeAreaView>
    {searching && <Search data={data} book={calendar || home ? undefined : book} anchor={anchor}
      open={(note, line) => { dismissSearch(); open(note, line); }} close={dismissSearch} />}
    {session && editingBook && (!session.original?.hidden || editingBook.unlocked) && <Editor key={session.draft.id ?? "new"} savedVariables={data.variables?.[editingBook.id]} remote={notes.find(n=>n.conflictOf===session.draft.id && n.revision===session.original?.revision) ?? notes.find(n=>n.id===session.draft.id)} acknowledge={acknowledge} session={session} book={editingBook} notes={notes} otherBytes={before} change={draft => change({ ...session, draft })}
      mutate={mutate} showStory={showStory} close={(createdId, target) => {
        const note = target && notes.find(n => n.id === target.noteId);
        if (note && target) { open(note, target.line + 1, undefined, ('chip' in target ? target.chip.start : undefined)); return; }
        edit(undefined);
        if (createdId && !calendar && book?.id === editingBook.id) requestAnimationFrame(() => list.current?.scrollToEnd({ animated: true }));
      }} />}
    {variable && variableBook && <VariableHistory view={variableBook} names={variable.names}
      close={() => setVariable(undefined)}
      jump={entry => {
        setVariable(undefined);
        const note = notes.find(n => n.id === entry.noteId);
        if (note) open(note, entry.line + 1, undefined, entry.chip.start);
      }} />}
    {panel?.kind === 'library' && <Library data={data} bookId={!home && !calendar ? book?.id : undefined} onToday={home} today={showToday}
      select={select} close={close} navigate={navigate} />}
    {panel?.kind === 'settings' && <SettingsSheet mutate={mutate} close={close} />}
    {panel?.kind === 'join' && <JoinSheet mutate={mutate} close={close} select={select} />}
    {panel?.kind === 'sync' && panelBook && <DevicesSheet key={panelBook.id} book={panelBook} mutate={mutate} close={close} />}
    {panel?.kind === 'unlock' && panelBook && <UnlockSheet key={panelBook.id} book={panelBook} protect={panel.protect} mutate={mutate} close={close} />}
    {(panel?.kind === 'create' || (panel?.kind === 'rename' && panelBook)) && <BookSheet
      key={panelBook?.id ?? 'new'} book={panelBook} mutate={mutate} close={close} select={select} deleted={deletedBook} />}
    {panel?.kind === 'destination' && <Sheet title={t('Wybierz notatnik', 'Choose notebook')} close={close}>
      {writable.map(b => <Row key={b.id} icon="book" color={b.color} label={b.name} onPress={() => create(b.id)} />)}
    </Sheet>}
    {menuNote && noteBook && <NoteMenu original={data.notes.find(n => n.id === menuNote.conflictOf)} note={menuNote} book={noteBook} mutate={mutate} navigate={navigate} open={() => open(menuNote)}
      close={close} movable={!!book} first={shown[0]?.id === menuNote.id} last={shown[shown.length - 1]?.id === menuNote.id} />}
  </>;
}

const tabletPaneMaxWidth = 1060;
const workspaceStyles = StyleSheet.create({
  layout: { flex: 1, flexDirection: 'row' },
  main: { minWidth: 0 },
  toolbar: { height: 62, paddingHorizontal: 12, paddingBottom: 0, borderBottomWidth: StyleSheet.hairlineWidth },
  noteFeed: { flex: 1, width: '100%', maxWidth: 820, alignSelf: 'center' },
});

function DockButton({ icon, label, fill, onPress }: { icon: IconName; label: string; fill: boolean; onPress: () => void }) {
  const { c } = useUI();
  return <Pressable onPress={onPress} accessibilityRole="button"
    style={({ pressed }) => [styles.row, styles.center, { flex: fill ? 1 : undefined, flexShrink: 1, minHeight: 52, paddingHorizontal: 16, gap: 8, borderRadius: 26, backgroundColor: pressed ? c.wash : undefined }]}>
    <Icon name={icon} size={21} />
    <Txt style={{ fontWeight: '500', flexShrink: 1 }}>{label}</Txt>
  </Pressable>;
}
