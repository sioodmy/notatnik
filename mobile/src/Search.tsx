import { useEffect, useMemo, useState } from 'react';
import { ActivityIndicator, FlatList, Keyboard, Pressable, StyleSheet, View } from 'react-native';
import { execute } from './native';
import type { Book, Hit, Note, Snapshot } from './model';
import { snippet } from './text';
import { Action, Button, Field, Icon, Layer, Txt, pageInset, styles, useBack, useUI } from './ui';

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
    <View style={[styles.row, { paddingHorizontal: 12, paddingVertical: 8, gap: 5, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line }]}>
      <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={close} color={c.dim} size={20} />
      <Field style={[styles.grow, { paddingHorizontal: 0, paddingVertical: 8, backgroundColor: 'transparent' }]}
        autoFocus placeholder={t('Szukaj w notatkach', 'Search notes')} value={query}
        returnKeyType="search" autoCorrect={false} onChangeText={setQuery} />
      {!!query && <Action icon="close-circle-outline" label={t('Wyczyść', 'Clear')} color={c.dim} size={18}
        style={{ width: 30 }} onPress={() => setQuery('')} />}
      {book && <Pressable onPress={() => setScoped(v => !v)} accessibilityRole="button"
        accessibilityLabel={scoped ? t('Szukaj we wszystkich notatnikach', 'Search all notebooks') : `${t('Szukaj w notatniku', 'Search in notebook')} ${book.name}`}
        style={[styles.row, { maxWidth: '30%', minHeight: 34, paddingHorizontal: 8, gap: 5, borderRadius: 9, backgroundColor: c.wash }]}>
        <Icon name={scoped ? 'book' : 'albums-outline'} size={13} color={scoped ? book.color : c.dim} />
        <Txt numberOfLines={1} style={{ fontSize: 13, flexShrink: 1 }}>{scoped ? book.name : t('Wszystkie', 'All notes')}</Txt>
      </Pressable>}
    </View>
    <FlatList data={hits} keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag"
      contentContainerStyle={{ paddingHorizontal: pageInset, paddingBottom: 24 }}
      ListHeaderComponent={hits.length ? <Txt muted style={{ fontSize: 14, paddingTop: 16 }}>{t('Wyniki', 'Results')} · {hits.length}</Txt> : null}
      keyExtractor={(hit, i) => `${hit.id}:${hit.line}:${i}`} ListEmptyComponent={<View style={[styles.center, { marginTop: 54, gap: 12 }]}>
        {busy ? <ActivityIndicator color={c.accent} /> : error ? <Button label={t('Błąd wyszukiwania · ponów', 'Search failed · retry')} onPress={() => setRetry(n => n + 1)} />
          : <>
            <Txt muted>{query.trim() ? t('Brak wyników', 'No results') : t('Wpisz tytuł lub fragment tekstu', 'Enter a title or text fragment')}</Txt>
          </>}
      </View>}
      renderItem={({ item }) => {
        const note = byId.get(item.id);
        if (!note) return null;
        return <Pressable accessibilityRole="button" onPress={() => { Keyboard.dismiss(); open(note, item.line); }}
          style={{ paddingVertical: 12, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line, gap: 4 }}>
          <View style={[styles.row, { gap: 7 }]}>
            {!!note.emoji && <Txt style={{ fontSize: 20 }}>{note.emoji}</Txt>}
            <Txt numberOfLines={1} style={[styles.grow, { fontSize: 16, fontWeight: '600' }]}>{note.title || t('Bez tytułu', 'Untitled')}</Txt>
            <Txt muted style={{ fontSize: 12 }}>{item.line ? `${t('Wiersz', 'Line')} ${item.line}` : t('Tytuł', 'Title')}</Txt>
          </View>
          {item.line > 0 && <Txt numberOfLines={2} style={{ fontSize: 15, lineHeight: 22, color: c.copy }}>{snippet(item.text, language)}</Txt>}
          <Txt muted style={{ fontSize: 12 }}>{data.books.find(b => b.id === note.bookId)?.name}</Txt>
        </Pressable>;
      }} />
  </Layer>;
}
