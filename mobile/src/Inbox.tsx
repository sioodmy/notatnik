import { useEffect, useMemo, useRef, useState } from 'react';
import { Alert, FlatList, StyleSheet, View } from 'react-native';
import Animated from 'react-native-reanimated';
import { Voice } from './Audio';
import type { Book, Mutate, Note } from './model';
import { matchRank } from './headingLinks';
import { QuickCaptureClip, QuickCaptureFeedback, quickNoteEntrance, useQuickCapture } from './QuickCapture';
import { noteStashes } from './stashData';
import { Action, Button, Field, Icon, Row, Sheet, Txt, pageInset, styles, useUI } from './ui';

export function Inbox({ book, books, entries, notes, mutate, onNavigationBlocked }: {
  book: Book; books: Book[]; entries: Note[]; notes: Note[]; mutate: Mutate; onNavigationBlocked: (blocked: boolean) => void;
}) {
  const { c, t, language, reduced } = useUI();
  const quick = useQuickCapture();
  const [filing, file] = useState<string>();
  const [targetId, selectTarget] = useState<string>();
  const [query, search] = useState('');
  const [saving, setSaving] = useState(false);
  const [feedback, setFeedback] = useState('');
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
    return notes.filter(note => note.bookId === book.id).flatMap(note => {
      const stashes = noteStashes(note);
      const ranks = [note.title || untitled, ...stashes.map(stash => stash.title)]
        .map(label => matchRank(label, query)).filter(rank => rank !== undefined);
      return ranks.length ? [{ note, stashes, rank: Math.min(...ranks) }] : [];
    }).sort((a, b) => a.rank - b.rank || b.note.modified - a.note.modified);
  }, [notes, book.id, query, t]);

  const destination = destinations.find(({ note }) => note.id === targetId);

  async function move(target?: Note, stashId?: string) {
    if (!source || busy.current) return;
    busy.current = true;
    setSaving(true);
    try {
      if (await mutate({ op: 'fileQuickNote', id: source.id, revision: source.revision, targetId: target?.id, targetRevision: target?.revision, stashId })) {
        file(undefined);
        setFeedback(stashId ? t('Przeniesiono do Stash.', 'Moved to Stash.')
          : target ? t('Dopisano do notatki.', 'Appended to note.')
            : t('Utworzono notatkę.', 'Note created.'));
      }
    } finally {
      busy.current = false;
      setSaving(false);
    }
  }

  return <>
    <FlatList data={shown} keyExtractor={note => note.id} style={styles.pane} keyboardShouldPersistTaps="handled"
      keyboardDismissMode="interactive" contentContainerStyle={{ paddingHorizontal: pageInset, paddingTop: 8, paddingBottom: 32, gap: 12 }}
      ListHeaderComponent={<View style={{ gap: 12 }}>
        {!book.readOnly && <View style={{ gap: 6, padding: 12, borderRadius: 16, backgroundColor: c.sheet, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
          <Field multiline value={quick.text} onChangeText={quick.setText}
            accessibilityLabel={t('Nowa szybka notatka', 'New quick note')}
            placeholder={t('Nowa szybka notatka…', 'New quick note…')} />
          <QuickCaptureClip quick={quick} />
          <Button icon="add-outline" label={t('Dodaj do skrzynki', 'Add to inbox')}
            onPress={() => { setFeedback(''); quick.capture(book); }}
            disabled={!quick.canSend || !quick.hasContent} style={{ alignSelf: 'flex-end' }} />
        </View>}
        <QuickCaptureFeedback quick={quick} books={books} />
        {!!feedback && <Txt muted accessibilityLiveRegion="polite" style={styles.small}>{feedback}</Txt>}
      </View>}
      ListEmptyComponent={<View style={[styles.center, { paddingVertical: 35, gap: 10 }]}>
        <Icon name="file-tray-outline" color={c.dim} size={26} />
        <Txt muted>{t('Skrzynka jest pusta', 'Your inbox is empty')}</Txt>
      </View>}
      renderItem={({ item }) => {
        const text = item.body.split('\n').filter(line => !item.media.some(clip => line.trim() === `!{${clip.id}}`)).join('\n').trim();
        const fresh = quick.status?.kind === 'saved' && quick.status.id === item.id && Date.now() - quick.status.at < 450;
        return <Animated.View entering={!reduced && fresh ? quickNoteEntrance : undefined}
          style={{ gap: 9, borderRadius: 18, padding: 14, borderColor: c.line, borderWidth: StyleSheet.hairlineWidth, backgroundColor: c.sheet }}>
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
            <Button icon="arrow-forward-outline" label={t('Przenieś do…', 'Move to…')} active
              onPress={() => { search(''); selectTarget(undefined); file(item.id); }} />
          </View>}
        </Animated.View>;
      }} />
    {source && <Sheet title={destination ? destination.note.title || t('Bez tytułu', 'Untitled') : t('Przenieś szybką notatkę', 'Move quick note')}
      back={destination ? () => { if (!saving) selectTarget(undefined); } : undefined}
      close={() => { if (!saving) file(undefined); }}
      footer={!destination && <Button icon="add-outline" solid label={t('Utwórz z tego notatkę', 'Create a note from this')} disabled={saving} onPress={() => move()} />}>
      <Txt muted numberOfLines={2} style={styles.small}>{source.title}</Txt>
      {destination ? <>
        {destination.stashes.map(stash => <Row key={stash.id} icon="file-tray-outline" label={stash.title || 'Stash'}
          disabled={saving} onPress={() => move(destination.note, stash.id)} />)}
        <Row icon="document-text-outline" label={t('Dopisz do treści notatki', 'Append to note body')}
          disabled={saving} onPress={() => move(destination.note)} />
      </> : <>
        <Field placeholder={t('Znajdź notatkę lub Stash…', 'Find a note or Stash…')} value={query} onChangeText={search} />
        {destinations.slice(0, 60).map(({ note, stashes }) => <Row key={note.id} icon={note.hidden ? 'lock-closed-outline' : 'document-text-outline'}
          label={note.title || t('Bez tytułu', 'Untitled')} detail={stashes.length ? `Stash · ${stashes.length}` : t('Dopisz do treści', 'Append to note')}
          disabled={saving} onPress={() => stashes.length ? selectTarget(note.id) : void move(note)} />)}
        {destinations.length > 60 && <Txt muted style={styles.small}>{t('Wpisz więcej znaków, aby zawęzić listę.', 'Type more to narrow the list.')}</Txt>}
        {!destinations.length && <Txt muted style={styles.small}>{t('Brak pasujących notatek.', 'No matching notes.')}</Txt>}
      </>}
    </Sheet>}
  </>;
}
