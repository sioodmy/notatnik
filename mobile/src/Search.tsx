import { useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, Animated, Easing, FlatList, Keyboard, Pressable, StyleSheet, TextInput, View, useWindowDimensions } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { execute } from './native';
import type { Book, Draft, Hit, Note, Snapshot } from './model';
import { draftSearchId } from './noteLinks';
import { mediaPattern, snippet } from './text';
import { Action, Button, Field, Icon, Layer, Txt, pageInset, styles, useBack, useUI } from './ui';

type Destinations = {
  draft: Draft;
  pick: (note: Note, line: number, preview: boolean) => void;
  create: (title: string, preview: boolean) => void;
  creating: boolean;
};

export type SearchAnchor = { x: number; y: number; width: number; height: number };

export function Search({ data, book, open, destinations, close, anchor }: {
  data: Pick<Snapshot, 'books' | 'notes'>; book?: Book;
  open?: (note: Note, line: number) => void; destinations?: Destinations; close: () => void; anchor?: SearchAnchor;
}) {
  const { t, c, language, reduced } = useUI();
  const origin = reduced ? undefined : anchor;
  const progress = useRef(new Animated.Value(origin ? 0 : 1)).current;
  const inputRef = useRef<TextInput>(null);
  const leaving = useRef(false);
  const { top } = useSafeAreaInsets();
  const { width } = useWindowDimensions();
  const barWidth = Math.min(760, width) - 24;
  useEffect(() => {
    if (!origin) return;
    const animation = Animated.timing(progress, { toValue: 1, duration: 280, easing: Easing.out(Easing.cubic), useNativeDriver: true });
    animation.start(({ finished }) => { if (finished && !leaving.current) inputRef.current?.focus(); });
    return () => animation.stop();
  }, [origin, progress]);
  const [query, setQuery] = useState('');
  const [scoped, setScoped] = useState(!!book);
  const [hits, setHits] = useState<Hit[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  const [browsing, browse] = useState<{ id: string; line: number }>();
  const [card, setCard] = useState(false);
  const draft = destinations?.draft;
  const bookId = draft?.bookId ?? (scoped ? book?.id : undefined);
  const byId = useMemo(() => {
    const notes = new Map(data.notes.filter(note => !note.inbox && (!draft || note.bookId === draft.bookId)).map(note => [note.id, note]));
    if (draft) {
      const id = draft.id ?? draftSearchId;
      notes.set(id, { ...draft, id, modified: Infinity, revision: draft.revision ?? '', hidden: notes.get(id)?.hidden ?? false });
    }
    return notes;
  }, [data.notes, draft]);
  const recent = useMemo(() => draft ? [...byId.values()].sort((a, b) => b.modified - a.modified)
    .map(note => ({ id: note.id, line: 0, text: '' })) : [], [draft, byId]);
  const matches = !query.trim() ? recent : hits;
  const back = browsing ? () => browse(undefined) : () => {
    if (destinations?.creating) return;
    if (!origin) return close();
    if (leaving.current) return;
    leaving.current = true;
    Keyboard.dismiss();
    Animated.timing(progress, { toValue: 0, duration: 190, easing: Easing.inOut(Easing.cubic), useNativeDriver: true })
      .start(({ finished }) => { if (finished) close(); });
  };
  useBack(back);
  useEffect(() => {
    let live = true;
    setHits([]);
    setError(false);
    setBusy(!!query.trim());
    if (!query.trim()) return;
    const timer = setTimeout(async () => {
      try {
        const results = await execute({
          op: 'search', query: query.trim(), ...(bookId ? { bookId } : {}),
          ...(draft ? { linkDraft: { id: draft.id, title: draft.title, body: draft.body } } : {}),
        });
        if (live) setHits(results);
      } catch {
        if (live) setError(true);
      } finally {
        if (live) setBusy(false);
      }
    }, 160);
    return () => { clearTimeout(timer); live = false; };
  }, [query, bookId, data.notes, retry, draft]);

  const choose = (note: Note, line: number) => {
    Keyboard.dismiss();
    if (destinations) destinations.pick(note, line, card);
    else open?.(note, line);
  };
  const preview = browsing && byId.get(browsing.id);
  const previewLines = useMemo(() => preview ? ['', ...preview.body.split('\n')] : [], [preview]);

  return <Layer keyboard transition={origin ? progress : undefined}>
    <Animated.View style={[styles.row, origin ? {
      marginHorizontal: 12, marginTop: 6, paddingHorizontal: 6, minHeight: 49, gap: 5,
      borderRadius: 13, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line, backgroundColor: c.wash,
      transform: [
        { translateY: progress.interpolate({ inputRange: [0, 1], outputRange: [origin.y + origin.height / 2 - top - 30.5, 0] }) },
        { translateX: progress.interpolate({ inputRange: [0, 1], outputRange: [origin.x + origin.width / 2 - width / 2, 0] }) },
        { scaleX: progress.interpolate({ inputRange: [0, 1], outputRange: [origin.width / barWidth, 1] }) },
        { scaleY: progress.interpolate({ inputRange: [0, 1], outputRange: [origin.height / 49, 1] }) },
      ], zIndex: 1,
    } : { paddingHorizontal: 12, paddingVertical: 8, gap: 5, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line }]}>
      <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={back} color={c.dim} size={20} />
      {preview ? <Txt numberOfLines={1} style={[styles.grow, { fontWeight: '700' }]}>{preview.title || t('Bez tytułu', 'Untitled')}</Txt>
      : <Field inputRef={inputRef} style={[styles.grow, { paddingHorizontal: 0, paddingVertical: 8, backgroundColor: 'transparent' }]}
          autoFocus={!origin} editable={!destinations?.creating}
          placeholder={destinations ? t('Znajdź miejsce lub wpisz tytuł…', 'Find a place or enter a title…') : t('Szukaj w notatkach', 'Search notes')}
          value={query} returnKeyType="search" autoCorrect={false} onChangeText={value => {
            setHits([]);
            setBusy(!!value.trim());
            setQuery(value);
          }} />}
      {!preview && !!query && <Action icon="close-circle-outline" label={t('Wyczyść', 'Clear')} color={c.dim} size={18}
        style={{ width: 30 }} onPress={() => setQuery('')} />}
      {book && (destinations
        ? <View style={[styles.row, { maxWidth: '34%', minHeight: 34, paddingHorizontal: 8, gap: 5, borderRadius: 9, backgroundColor: c.tint }]}>
            <Icon name="book" size={13} color={book.color} />
            <Txt numberOfLines={1} style={{ fontSize: 13, flexShrink: 1 }}>{book.name}</Txt>
          </View>
        : <Pressable onPress={() => setScoped(v => !v)} accessibilityRole="button"
            accessibilityLabel={scoped ? t('Szukaj we wszystkich notatnikach', 'Search all notebooks') : `${t('Szukaj w notatniku', 'Search in notebook')} ${book.name}`}
            style={[styles.row, { maxWidth: '30%', minHeight: 34, paddingHorizontal: 8, gap: 5, borderRadius: 9, backgroundColor: c.wash }]}>
            <Icon name={scoped ? 'book' : 'albums-outline'} size={13} color={scoped ? book.color : c.dim} />
            <Txt numberOfLines={1} style={{ fontSize: 13, flexShrink: 1 }}>{scoped ? book.name : t('Wszystkie', 'All notes')}</Txt>
          </Pressable>)}
    </Animated.View>
    {destinations && <View style={{ paddingHorizontal: pageInset, paddingVertical: 10, gap: 8,
      borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
      <View style={[styles.row, { alignSelf: 'flex-start', borderRadius: 10, padding: 3, gap: 2, backgroundColor: c.wash }]}>
        {([false, true] as const).map(value => <Pressable key={String(value)} accessibilityRole="button"
          accessibilityState={{ selected: card === value, disabled: destinations.creating }}
          disabled={destinations.creating} onPress={() => setCard(value)} style={[styles.row, {
            minHeight: 34, borderRadius: 8, paddingHorizontal: 10, gap: 6, backgroundColor: card === value ? c.paper : undefined,
          }]}>
          <Icon name={value ? 'document-text-outline' : 'link-outline'} size={15} color={card === value ? c.accent : c.dim} />
          <Txt style={{ fontSize: 13, fontWeight: '600', color: card === value ? c.ink : c.dim }}>
            {value ? t('Karta', 'Card') : t('Pigułka', 'Pill')}
          </Txt>
        </Pressable>)}
      </View>
      {!preview && <Pressable accessibilityRole="button" disabled={destinations.creating}
        accessibilityState={{ busy: destinations.creating }} onPress={() => {
          Keyboard.dismiss();
          destinations.create(query, card);
        }} style={({ pressed }) => [styles.row, { minHeight: 54, gap: 10, padding: 6, borderRadius: 10,
          backgroundColor: pressed ? c.wash : undefined }]}>
        <View style={[styles.center, { width: 36, height: 36, borderRadius: 10, backgroundColor: c.tint }]}>
          {destinations.creating ? <ActivityIndicator size="small" color={c.accent} /> : <Icon name="add" size={22} color={c.accent} />}
        </View>
        <View style={styles.grow}>
          <Txt style={{ fontSize: 15, fontWeight: '700' }}>{t('Utwórz podnotatkę', 'Create subnote')}</Txt>
          <Txt muted numberOfLines={1} style={{ fontSize: 13 }}>
            {query.trim() || t('Nowa notatka z linkiem w bieżącej', 'A new note linked here')}
          </Txt>
        </View>
        <Icon name="chevron-forward" size={16} color={c.dim} />
      </Pressable>}
    </View>}
    <Animated.View style={{ flex: 1, opacity: progress.interpolate({ inputRange: [0, 0.45, 1], outputRange: [0, 0, 1] }) }}>
    {preview && browsing ? <FlatList key="locations" data={previewLines} keyboardShouldPersistTaps="handled"
      initialScrollIndex={Math.min(previewLines.length - 1, Math.max(0, browsing.line - 2))}
      getItemLayout={(_, index) => ({ index, length: 48, offset: index * 48 })}
      keyExtractor={(_, index) => String(index)} contentContainerStyle={{ paddingHorizontal: pageInset, paddingBottom: 24 }}
      renderItem={({ item, index }) => {
        const label = index ? lineLabel(preview, item, language) || t('Pusty wiersz', 'Empty line') : t('Początek notatki', 'Start of note');
        return <Pressable accessibilityRole="button" accessibilityLabel={`${t('Wstaw link', 'Insert link')} · ${label}`}
          onPress={() => choose(preview, index)} style={({ pressed }) => [styles.row, {
            height: 48, gap: 9, paddingHorizontal: 8, borderRadius: 8,
            backgroundColor: index === browsing.line || pressed ? c.tint : c.paper,
          }]}>
          <Txt muted style={{ width: 28, textAlign: 'right', fontSize: 12 }}>{index || '↥'}</Txt>
          <Txt numberOfLines={1} style={[styles.grow, { fontSize: 15 }]}>{label}</Txt>
          <Icon name="link-outline" size={17} color={c.accent} />
        </Pressable>;
      }} />
    : <FlatList key="results" data={matches} keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag"
      contentContainerStyle={{ paddingHorizontal: pageInset, paddingBottom: 24 }}
      ListHeaderComponent={matches.length ? <Txt muted style={{ fontSize: 14, paddingTop: 16 }}>
        {!query.trim() && destinations ? t('Wybierz notatkę', 'Choose a note') : `${t('Wyniki', 'Results')} · ${matches.length}`}
      </Txt> : null}
      keyExtractor={(hit, i) => `${hit.id}:${hit.line}:${i}`} ListEmptyComponent={<View style={[styles.center, { marginTop: 54, gap: 12 }]}>
        {busy ? <ActivityIndicator color={c.accent} /> : error ? <Button label={t('Błąd wyszukiwania · ponów', 'Search failed · retry')} onPress={() => setRetry(n => n + 1)} />
          : <Txt muted>{query.trim() ? t('Brak wyników', 'No results') : t('Wpisz tytuł lub fragment tekstu', 'Enter a title or text fragment')}</Txt>}
      </View>}
      renderItem={({ item }) => {
        const note = byId.get(item.id);
        if (!note) return null;
        const showLines = () => { Keyboard.dismiss(); browse({ id: note.id, line: item.line }); };
        return <View style={[styles.row, { borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line, gap: 6 }]}>
          <Pressable accessibilityRole="button"
            onPress={destinations && item.line === 0 ? showLines : () => choose(note, item.line)}
            style={({ pressed }) => [styles.grow, { paddingVertical: 12, gap: 4, opacity: pressed ? 0.6 : 1 }]}>
            <View style={[styles.row, { gap: 7 }]}>
              {!!note.emoji && <Txt style={{ fontSize: 20 }}>{note.emoji}</Txt>}
              <Txt numberOfLines={1} style={[styles.grow, { fontSize: 16, fontWeight: '600' }]}>{note.title || t('Bez tytułu', 'Untitled')}</Txt>
              {(!destinations || item.line > 0) && <Txt muted style={{ fontSize: 12 }}>
                {item.line ? `${t('Wiersz', 'Line')} ${item.line}` : t('Tytuł', 'Title')}
              </Txt>}
              {destinations && <Icon name={item.line === 0 ? 'chevron-forward' : 'link-outline'} size={16} color={c.accent} />}
            </View>
            {item.line > 0 && <Txt numberOfLines={2} style={{ fontSize: 15, lineHeight: 22, color: c.copy }}>{lineLabel(note, item.text, language)}</Txt>}
            {!destinations && <Txt muted style={{ fontSize: 12 }}>{data.books.find(b => b.id === note.bookId)?.name}</Txt>}
          </Pressable>
          {destinations && item.line > 0 && <Action icon="list-outline" color={c.dim}
            label={t('Wybierz inny wiersz', 'Choose another line')} onPress={showLines} />}
        </View>;
      }} />}
    </Animated.View>
  </Layer>;
}

export function lineLabel(note: Pick<Note, 'media'>, raw: string, language: 'pl' | 'en') {
  const mediaId = mediaPattern.exec(raw)?.[1];
  return mediaId ? note.media.find(item => item.id === mediaId)?.title || '' : snippet(raw, language);
}
