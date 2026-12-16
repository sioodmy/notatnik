import { useEffect, useMemo, useRef, useState } from 'react';
import { Alert, FlatList, StyleSheet, View } from 'react-native';
import { Voice } from './Audio';
import type { Book, Mutate, Note } from './model';
import { matchRank } from './headingLinks';
import { Action, Button, Field, Row, Sheet, Txt, pageInset, styles, useUI } from './ui';

export function Inbox({ book, entries, notes, mutate, onNavigationBlocked }: {
  book: Book; entries: Note[]; notes: Note[]; mutate: Mutate; onNavigationBlocked: (blocked: boolean) => void;
}) {
  const { c, t, language } = useUI();
  const [filing, file] = useState<string>();
  const [query, search] = useState('');
  const [saving, setSaving] = useState(false);
  const busy = useRef(false);
  const shown = useMemo(() => entries.filter(note => note.bookId === book.id).sort((a, b) => b.modified - a.modified), [entries, book.id]);
  const source = shown.find(note => note.id === filing);
  const filingOpen = !!source;
  useEffect(() => {
    if (!filingOpen) return;
    onNavigationBlocked(true);
    return () => onNavigationBlocked(false);
  }, [filingOpen, onNavigationBlocked]);
  const destinations = useMemo(() => {
    const untitled = t('Bez tytułu', 'Untitled');
    return notes.filter(note => note.bookId === book.id && matchRank(note.title || untitled, query) !== undefined)
      .sort((a, b) => b.modified - a.modified);
  }, [notes, book.id, query, t]);

  async function move(target?: Note) {
    if (!source || busy.current) return;
    busy.current = true;
    setSaving(true);
    try {
      if (await mutate({ op: 'fileQuickNote', id: source.id, revision: source.revision, targetId: target?.id, targetRevision: target?.revision })) {
        file(undefined);
      }
    } finally {
      busy.current = false;
      setSaving(false);
    }
  }

  return <>
    <FlatList data={shown} keyExtractor={note => note.id} style={styles.pane} contentContainerStyle={{ paddingHorizontal: pageInset, paddingTop: 8, paddingBottom: 32, gap: 12 }}
      ListEmptyComponent={<Txt muted style={[styles.small, { paddingVertical: 22 }]}>
        {t('Szybkie notatki z ekranu Dzisiaj pojawią się tutaj.', 'Quick notes from Today will appear here.')}
      </Txt>}
      renderItem={({ item }) => {
        const text = item.body.split('\n').filter(line => !item.media.some(clip => line.trim() === `!{${clip.id}}`)).join('\n').trim();
        return <View style={{ gap: 9, borderRadius: 18, padding: 14, borderColor: c.line, borderWidth: StyleSheet.hairlineWidth, backgroundColor: c.sheet }}>
          <Txt muted style={{ fontSize: 12 }}>{new Date(item.modified).toLocaleString(language === 'pl' ? 'pl-PL' : 'en-GB',
            { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })}</Txt>
          {!!text && <Txt selectable style={{ lineHeight: 23 }}>{text}</Txt>}
          {item.media.map(media => media.kind === 'audio' && media.files[0] && <Voice key={media.id} file={media.files[0]}
            title={media.title} peaks={media.peaks} transcript={media.transcript} media={media} />)}
          {!book.readOnly && <View style={[styles.row, { justifyContent: 'flex-end' }]}>
            <Action icon="trash-outline" color={c.dim} size={16} label={t('Usuń szybką notatkę', 'Delete quick note')}
              onPress={() => Alert.alert(t('Usunąć szybką notatkę?', 'Delete quick note?'), undefined, [
                { text: t('Anuluj', 'Cancel'), style: 'cancel' },
                { text: t('Usuń', 'Delete'), style: 'destructive', onPress: () => void mutate({ op: 'deleteNote', id: item.id, revision: item.revision }) },
              ])} />
            <Button icon="arrow-forward-outline" label={t('Przenieś do…', 'Move to…')} onPress={() => { search(''); file(item.id); }} />
          </View>}
        </View>;
      }} />
    {source && <Sheet title={t('Przenieś do notatki', 'Move to note')} close={() => file(undefined)}
      footer={<Button icon="add-outline" solid label={t('Utwórz z tego notatkę', 'Create a note from this')} disabled={saving} onPress={() => move()} />}>
      <Field placeholder={t('Znajdź notatkę…', 'Find a note…')} value={query} onChangeText={search} />
      {destinations.slice(0, 60).map(note => <Row key={note.id} icon={note.hidden ? 'lock-closed-outline' : 'document-text-outline'}
        label={note.title || t('Bez tytułu', 'Untitled')} disabled={saving} onPress={() => move(note)} />)}
      {destinations.length > 60 && <Txt muted style={styles.small}>{t('Wpisz więcej znaków, aby zawęzić listę.', 'Type more to narrow the list.')}</Txt>}
      {!destinations.length && <Txt muted style={styles.small}>{t('Brak pasujących notatek.', 'No matching notes.')}</Txt>}
    </Sheet>}
  </>;
}
