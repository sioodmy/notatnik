import { useEffect, useMemo, useState } from 'react';
import { ActivityIndicator, FlatList, Keyboard, Pressable, View } from 'react-native';
import { execute } from './native';
import type { Book, Hit, Note, Snapshot } from './model';
import { snippet } from './text';
import { Action, Button, Field, Icon, Layer, Segments, Txt, styles, useBack, useUI } from './ui';

export function Search({ data, book, open, close }: {
  data: Snapshot; book?: Book; open: (note: Note, line: number) => void; close: () => void;
}) {
  const { t, c, language } = useUI();
  const [query, setQuery] = useState('');
  const [scoped, setScoped] = useState(!!book);
  const [hits, setHits] = useState<Hit[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  const byId = useMemo(() => new Map(data.notes.map(note => [note.id, note])), [data.notes]);
  const bookId = scoped ? book?.id : undefined;
  useBack(close);
  useEffect(() => { setHits([]); }, [query, bookId]);
  useEffect(() => {
    let live = true;
    setError(false);
    setBusy(!!query.trim());
    if (!query.trim()) return;
    const timer = setTimeout(async () => {
      try {
        const results = await execute({ op: 'search', query: query.trim(), ...(bookId ? { bookId } : {}) });
        if (live) setHits(results);
      } catch {
        if (live) setError(true);
      } finally {
        if (live) setBusy(false);
      }
    }, 160);
    return () => { clearTimeout(timer); live = false; };
  }, [query, bookId, data.notes, retry]);
  return <Layer keyboard>
    <View style={[styles.row, styles.pad, { paddingHorizontal: 14, gap: 4 }]}>
      <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={close} />
      <Field style={styles.grow} autoFocus placeholder={t('Szukaj w notatkach', 'Search notes')} value={query}
        returnKeyType="search" autoCorrect={false} onChangeText={setQuery} />
      {!!query && <Action icon="close-circle" label={t('Wyczyść', 'Clear')} color={c.dim} onPress={() => setQuery('')} />}
    </View>
    {book && <View style={{ paddingHorizontal: 20, marginBottom: 10 }}>
      <Segments<number> items={[[1, book.name], [0, t('Wszystkie', 'All notes')]]} value={+scoped} onChange={v => setScoped(!!v)} />
    </View>}
    <FlatList data={hits} keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag" contentContainerStyle={{ paddingHorizontal: 22 }}
      keyExtractor={(hit, i) => `${hit.id}:${hit.line}:${i}`} ListEmptyComponent={<View style={[styles.center, { marginTop: 54, gap: 12 }]}>
        {busy ? <ActivityIndicator color={c.accent} /> : error ? <Button label={t('Błąd wyszukiwania · ponów', 'Search failed · retry')} onPress={() => setRetry(n => n + 1)} />
          : <>
            <Icon name="search-outline" size={36} color={c.dim} />
            <Txt muted>{query.trim() ? t('Brak wyników', 'No results') : t('Wpisz tytuł lub fragment tekstu', 'Enter a title or text fragment')}</Txt>
          </>}
      </View>}
      renderItem={({ item }) => {
        const note = byId.get(item.id);
        if (!note) return null;
        return <Pressable accessibilityRole="button" onPress={() => { Keyboard.dismiss(); open(note, item.line); }}
          style={{ paddingVertical: 16, borderBottomWidth: 1, borderColor: c.line, gap: 6 }}>
          <Txt numberOfLines={1} style={{ fontSize: 18, fontWeight: '600' }}>{note.emoji} {note.title || t('Bez tytułu', 'Untitled')}</Txt>
          {item.line > 0 && <Txt numberOfLines={3} style={{ lineHeight: 23 }}>{snippet(item.text, language)}</Txt>}
          <Txt muted style={styles.small}>{data.books.find(b => b.id === note.bookId)?.name} · {item.line ? `${t('Wiersz', 'Line')} ${item.line}` : t('Tytuł', 'Title')}</Txt>
        </Pressable>;
      }} />
  </Layer>;
}
