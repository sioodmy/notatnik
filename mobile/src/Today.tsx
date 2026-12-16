import { useEffect, useMemo, useRef, useState } from 'react';
import { AppState, Keyboard, Pressable, ScrollView, StyleSheet, useWindowDimensions, View } from 'react-native';
import { useReanimatedKeyboardAnimation } from 'react-native-keyboard-controller';
import Animated, { useAnimatedStyle } from 'react-native-reanimated';
import { advance, formatDate, today } from './dates';
import { mediaBytes, maxBytes, type Book, type Media, type Mutate, type Note, type Occurrence, type Routine, type Snapshot } from './model';
import { execute } from './native';
import { RoutineCard, RoutineForm } from './RoutineWidget';
import { placedRoutines } from './routineData';
import { snippet } from './text';
import { extractTimesSkipping, formatTimeSpec } from './timeNlp';
import { Action, Button, Field, Icon, Row, Sheet, Txt, pageInset, styles, useUI } from './ui';
import { useVoiceCapture } from './VoiceCapture';
import type { SearchAnchor } from './Search';

export function Today({ data, notes, mutate, library, libraryLabel, search, inbox, calendar, open, paneWidth, expanded, split, onNavigationBlocked }: {
  data: Snapshot;
  notes: Note[];
  mutate: Mutate;
  library: () => void;
  libraryLabel: string;
  search: (anchor?: SearchAnchor) => void;
  inbox: (book: Book) => void;
  calendar: () => void;
  open: (note: Note, line: number, column?: number) => void;
  paneWidth: number;
  expanded: boolean;
  split: boolean;
  onNavigationBlocked: (blocked: boolean) => void;
}) {
  const { c, t, language, reduced } = useUI();
  const { fontScale } = useWindowDimensions();
  const wide = split && fontScale <= 1.25;
  const stackedEvents = paneWidth < 360 || fontScale > 1.25;
  const [day, setDay] = useState(today);
  const [bookId, chooseBook] = useState<string>();
  const [choosing, choose] = useState(false);
  const [routine, editRoutine] = useState<Routine>();
  const [events, setEvents] = useState<Occurrence[]>();
  const [eventsError, setEventsError] = useState(false);
  const [retry, setRetry] = useState(0);
  const searchFrame = useRef<View>(null);
  const writable = data.books.filter(book => !book.readOnly);
  const target = writable.find(book => book.id === (bookId ?? data.quickBook)) ?? writable[0];
  const inboxCount = data.notes.filter(note => note.inbox && note.bookId === target?.id).length;
  const legacyRoutines = data.routines ?? [];
  const routines = useMemo(() => placedRoutines(notes), [notes]);
  const stamp = notes.map(note => note.revision).join(',');
  const keyboard = useReanimatedKeyboardAnimation();
  const keyboardSpace = useAnimatedStyle(() => ({ height: Math.max(0, -keyboard.height.value) }));

  useEffect(() => {
    const refresh = () => setDay(today());
    const timer = setInterval(refresh, 15000);
    const sub = AppState.addEventListener('change', state => { if (state === 'active') refresh(); });
    return () => { clearInterval(timer); sub.remove(); };
  }, []);
  useEffect(() => {
    let current = true;
    setEventsError(false);
    void execute({ op: 'upcoming', day }).then(
      result => { if (current) setEvents(result); },
      () => { if (current) setEventsError(true); },
    );
    return () => { current = false; };
  }, [day, stamp, retry]);

  const [text, setText] = useState('');
  const [clip, setClip] = useState<Media>();
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState<string>();
  const busy = useRef(false);
  const voice = useVoiceCapture({
    disabled: !target || saving || !!clip,
    limit: Math.max(0, maxBytes - data.notes.reduce((sum, n) => n.bookId === target?.id ? sum + mediaBytes(n.media) : sum, 0)),
    onVoiceReady: media => {
      setClip(media);
      void capture(media);
    },
  });
  const navigationBlocked = choosing || !!routine || voice.active || saving;
  useEffect(() => {
    if (!navigationBlocked) return;
    onNavigationBlocked(true);
    return () => onNavigationBlocked(false);
  }, [navigationBlocked, onNavigationBlocked]);
  async function capture(audio = clip) {
    if (busy.current || !target || (!text.trim() && !audio)) return;
    busy.current = true;
    setSaving(true);
    try {
      if (await mutate({ op: 'captureQuickNote', bookId: target.id, text, audio })) {
        setText('');
        setClip(undefined);
        setSaved(target.name);
      }
    } finally {
      busy.current = false;
      setSaving(false);
    }
  }

  const card = [dashboardStyles.card, { borderColor: c.line, backgroundColor: c.sheet }];
  const eventRows = events?.flatMap(hit => {
    const note = notes.find(n => n.id === hit.id);
    return note ? [{ hit, note }] : [];
  }).slice(0, 3) ?? [];
  const tomorrow = advance(day, { unit: 'd', every: 1 }, 1);
  const title = t('Szybka notatka', 'Quick note');
  const composer = <View style={card}>
    <View style={styles.row}>
      <Txt accessibilityRole="header" style={[dashboardStyles.heading, styles.grow]}>{title}</Txt>
      {target && <Pressable accessibilityRole="button"
        accessibilityLabel={inboxCount > 0 ? t(`Skrzynka, ${inboxCount}`, `Inbox, ${inboxCount}`) : t('Skrzynka', 'Inbox')}
        onPress={() => inbox(target)} disabled={voice.active || saving}
        style={({ pressed }) => [styles.row, dashboardStyles.secondaryAction, { opacity: pressed || voice.active || saving ? 0.55 : 1 }]}>
        <Icon name="file-tray-outline" color={c.dim} size={17} />
        <Txt muted style={dashboardStyles.actionLabel}>{t('Skrzynka', 'Inbox')}</Txt>
        {inboxCount > 0 && <Txt style={[dashboardStyles.count, { backgroundColor: c.wash }]}>{inboxCount}</Txt>}
      </Pressable>}
    </View>
    <Field multiline accessibilityLabel={title} maxLength={32768} editable={!!target && !saving} value={text}
      onChangeText={value => { setText(value); setSaved(undefined); }}
      placeholder={t('Co chcesz zapamiętać?', 'What do you want to remember?')}
      style={[dashboardStyles.field, { borderColor: c.line }]} />
    {clip && <View style={styles.row}>
      <Icon name="mic-outline" color={c.accent} size={16} />
      <Txt muted style={styles.grow} numberOfLines={1}>{clip.title}</Txt>
      <Action icon="close" label={t('Usuń nagranie', 'Remove recording')} disabled={saving} onPress={() => setClip(undefined)} />
    </View>}
    <View style={[styles.row, dashboardStyles.composerFooter]}>
      {writable.length > 1 && target ? <Pressable accessibilityRole="button" disabled={voice.active || saving}
        accessibilityLabel={t(`Wybierz notatnik. Wybrany: ${target.name}`, `Choose notebook. Selected: ${target.name}`)}
        onPress={() => { Keyboard.dismiss(); choose(true); }}
        style={({ pressed }) => [styles.row, dashboardStyles.destination, { opacity: pressed || voice.active || saving ? 0.65 : 1 }]}>
        <Icon name="book" color={target.color} size={16} />
        <Txt muted numberOfLines={1} style={dashboardStyles.destinationName}>{target.name}</Txt>
        <Icon name="chevron-down" size={12} color={c.dim} />
      </Pressable> : <View style={[styles.row, dashboardStyles.destination]}>
        {target && <Icon name="book" color={target.color} size={16} />}
        <Txt muted numberOfLines={2} style={dashboardStyles.destinationName}>{target?.name ?? t('Brak notatnika z edycją', 'No writable notebook')}</Txt>
      </View>}
      {!clip && <Action icon="mic-outline" label={t('Nagraj głosówkę', 'Record voice note')} disabled={!target || voice.active || saving}
        color={c.dim} style={{ borderWidth: 1, borderColor: c.line, borderRadius: 10 }}
        onPress={() => { Keyboard.dismiss(); setSaved(undefined); voice.startVoice(); }} />}
      <Button solid style={{ borderRadius: 10 }} label={saving ? t('Zapisuję…', 'Saving…') : t('Zapisz', 'Save')}
        disabled={!target || saving || voice.active || (!text.trim() && !clip)} onPress={() => void capture()} />
    </View>
    {saved && <Txt muted accessibilityLiveRegion="polite" style={{ fontSize: 13, color: c.accent }}>
      {t('Zapisano w skrzynce', 'Saved to inbox')} · {saved}
    </Txt>}
  </View>;
  const upcoming = <View style={card}>
    <Txt accessibilityRole="header" style={dashboardStyles.heading}>{t('Najbliższe terminy', 'Upcoming events')}</Txt>
    {eventsError ? <Button label={t('Ponów wczytywanie', 'Retry loading')} onPress={() => setRetry(n => n + 1)} /> :
      eventRows.length ? <View>{eventRows.map(({ hit, note }) => {
        const date = hit.date === day ? t('Dzisiaj', 'Today') : hit.date === tomorrow ? t('Jutro', 'Tomorrow') : formatDate(hit.date, language);
        const noteTitle = note.title.trim() || t('Bez tytułu', 'Untitled');
        const excerpt = snippet(hit.text ?? '', language, true);
        const time = hit.timeLabel && extractTimesSkipping(excerpt)[0];
        const summary = time && time.start === 0 && formatTimeSpec(time.spec) === hit.timeLabel
          ? excerpt.slice(time.end).replace(/^[\s:–—,-]+/, '')
          : excerpt;
        return <Pressable key={`${hit.id}:${hit.date}:${hit.line}:${hit.column}`}
          accessibilityRole="button" onPress={() => open(note, hit.line, hit.column)}
          style={({ pressed }) => [styles.row, dashboardStyles.event, { borderColor: c.line, opacity: pressed ? 0.65 : 1 }]}>
          <View style={[stackedEvents ? styles.grow : styles.row, dashboardStyles.eventContent]}>
            <View style={stackedEvents ? dashboardStyles.eventDateInline : dashboardStyles.eventDate}>
              <Txt style={{ fontSize: 13, fontWeight: '600', color: hit.date === day ? c.accent : c.ink }}>{date}</Txt>
              {!!hit.timeLabel && <Txt muted style={{ fontSize: 12 }}>{hit.timeLabel}</Txt>}
            </View>
            <View style={!stackedEvents && styles.grow}>
              <Txt numberOfLines={2} style={{ fontWeight: '600' }}>{summary || noteTitle}</Txt>
              {!!summary && summary !== noteTitle && <Txt muted numberOfLines={1} style={{ fontSize: 13 }}>{noteTitle}</Txt>}
            </View>
          </View>
          <Icon name="chevron-forward" size={15} color={c.dim} />
        </Pressable>;
      })}</View> : <Txt muted style={styles.small}>{events ? t('Brak terminów w najbliższych 7 dniach.', 'No events in the next 7 days.') : t('Wczytywanie…', 'Loading…')}</Txt>}
    <View style={{ borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
      <Button icon="calendar-clear-outline" label={t('Otwórz kalendarz', 'Open calendar')} onPress={calendar}
        style={{ alignSelf: 'flex-start', paddingHorizontal: 0 }} />
    </View>
  </View>;
  const routineSection = <View style={dashboardStyles.routines}>
    <Txt accessibilityRole="header" style={dashboardStyles.heading}>{t('Rutyny', 'Routines')}</Txt>
    {!routines.length && !legacyRoutines.length && <View style={card}><Txt muted style={styles.small}>
      {t('Dodaj rutynę z menu + w dowolnej notatce.', 'Add a routine from the + menu in any note.')}
    </Txt></View>}
    {routines.map(({ routine, note, mediaId, line }) => {
      const book = data.books.find(owner => owner.id === note.bookId);
      if (!book) return null;
      return <RoutineCard key={`${note.id}:${mediaId}`} routine={routine} day={day} historyCollapsible
        check={book.readOnly ? undefined : (itemId, date, checked) => mutate({
          op: 'checkRoutine', id: routine.id, noteId: note.id, mediaId, itemId, day: date, checked,
        })}
        source={{ label: `${book.name} / ${note.title || t('Bez tytułu', 'Untitled')}`, color: book.color, open: () => open(note, line) }} />;
    })}
    {legacyRoutines.map(item => <RoutineCard key={item.id} routine={item} day={day} historyCollapsible
      check={(itemId, date, checked) => mutate({ op: 'checkRoutine', id: item.id, itemId, day: date, checked })}
      edit={() => editRoutine(item)} />)}
  </View>;

  return <View style={styles.grow}>
    <ScrollView keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag"
      contentContainerStyle={{ paddingHorizontal: pageInset, paddingTop: 16, paddingBottom: 22, gap: 18 }}>
      <View style={[dashboardStyles.header, wide && dashboardStyles.headerWide, { borderColor: c.line }]}>
        <View style={[styles.row, styles.grow]}>
          <Action icon="sidebar" label={libraryLabel} onPress={library} size={22} disabled={expanded && navigationBlocked}
            style={{ borderRadius: 10, borderWidth: 1, borderColor: c.line }} />
          <View style={styles.grow}>
            <Txt accessibilityRole="header" style={[styles.title, { letterSpacing: -1 }]}>{t('Dzisiaj', 'Today')}</Txt>
            <Txt muted style={{ fontSize: 14 }}>{formatDate(day, language, { weekday: 'long', month: 'long', day: 'numeric' })}</Txt>
          </View>
        </View>
        <View ref={searchFrame} collapsable={false} style={wide && { width: '43%', maxWidth: 300 }}>
          <Pressable accessibilityRole="button" onPress={() => {
            if (expanded || reduced || !searchFrame.current) search();
            else searchFrame.current.measureInWindow((x, y, w, h) => search(w > 0 ? { x, y, width: w, height: h } : undefined));
          }} style={({ pressed }) => [styles.row, dashboardStyles.search, { borderColor: c.line, backgroundColor: pressed ? c.wash : c.sheet }]}>
            <Icon name="search-outline" color={c.dim} size={19} />
            <Txt muted style={[styles.grow, { fontSize: 15 }]}>{t('Szukaj w notatkach…', 'Search notes…')}</Txt>
          </Pressable>
        </View>
      </View>
      {wide ? <View style={dashboardStyles.split}>
        <View style={[dashboardStyles.column, { flex: 1.35 }]}>{composer}{routineSection}</View>
        <View style={[dashboardStyles.column, styles.grow]}>{upcoming}</View>
      </View> : <View style={dashboardStyles.column}>{composer}{upcoming}{routineSection}</View>}
      <Animated.View pointerEvents="none" style={keyboardSpace} />
    </ScrollView>
    {voice.overlay}
    {choosing && <Sheet title={t('Zapisz do skrzynki', 'Save to inbox')} close={() => choose(false)}>
      {writable.map(book => <Row key={book.id} icon="book" color={book.color} label={book.name}
        end={book.id === target?.id && <Icon name="checkmark" size={18} color={c.accent} />}
        onPress={() => { chooseBook(book.id); choose(false); }} />)}
    </Sheet>}
    {routine && <RoutineForm routine={routine} close={() => editRoutine(undefined)}
      save={async (title, items) => !!await mutate({ op: 'saveRoutine', id: routine.id, title, items, day: today() })}
      remove={async () => !!await mutate({ op: 'deleteRoutine', id: routine.id })} />}
  </View>;
}

const dashboardStyles = StyleSheet.create({
  header: { gap: 14, paddingBottom: 16, borderBottomWidth: 1 },
  headerWide: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' },
  search: { minHeight: 46, borderRadius: 10, paddingHorizontal: 12, paddingVertical: 8, borderWidth: 1 },
  card: { borderRadius: 16, padding: 14, gap: 8, borderWidth: 1 },
  heading: { fontSize: 17, fontWeight: '600' },
  secondaryAction: { minHeight: 44, gap: 5, flexShrink: 1 },
  actionLabel: { fontSize: 14, fontWeight: '500', flexShrink: 1 },
  count: { borderRadius: 6, overflow: 'hidden', paddingHorizontal: 5, fontSize: 12, fontWeight: '600' },
  field: { minHeight: 86, maxHeight: 176, textAlignVertical: 'top', borderRadius: 10, borderWidth: 1 },
  composerFooter: { gap: 6, flexWrap: 'wrap' },
  destination: { flex: 1, minWidth: 84, minHeight: 44, gap: 6 },
  destinationName: { flexShrink: 1, fontSize: 13 },
  split: { flexDirection: 'row', alignItems: 'flex-start', gap: 18 },
  column: { minWidth: 0, gap: 18 },
  routines: { minWidth: 0, gap: 9 },
  event: { minHeight: 54, borderTopWidth: StyleSheet.hairlineWidth, paddingVertical: 9 },
  eventContent: { flex: 1, minWidth: 0, gap: 4 },
  eventDate: { width: 83, gap: 2 },
  eventDateInline: { flexDirection: 'row', alignItems: 'baseline', flexWrap: 'wrap', columnGap: 8 },
});
