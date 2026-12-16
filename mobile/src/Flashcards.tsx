import { randomUUID } from 'expo-crypto';
import { useMemo, useState } from 'react';
import { Alert, Pressable, StyleSheet, View } from 'react-native';
import { maxCards, maxSide, maxTitle, readDeck, tones, validSide, validTitle, type Card, type Deck, type Tone } from './flashcardData';
import type { Media } from './model';
import { Action, Button, Field, Row, Sheet, Txt, styles, useUI } from './ui';

export type DeckEdit = { kind: 'menu' | 'card' | 'appearance'; card?: string };
export type DeckChange = (apply: (deck: Deck) => Deck, title?: string) => boolean;

const colors = { blue: '#4285d4', mint: '#349879', lilac: '#9468ca' };

export function Flashcards({ media, compact, open, edit }: {
  media: Media; compact?: boolean; open?: () => void; edit?: (edit: DeckEdit) => void;
}) {
  const { c, t } = useUI();
  const deck = useMemo(() => readDeck(media.text), [media.text]);
  const [index, setIndex] = useState(0);
  const [revealed, setRevealed] = useState<string>();
  if (!deck) return <Txt muted>{t('Nie można odczytać fiszek.', 'Could not read the flashcards.')}</Txt>;
  const count = deck.cards.length;
  const current = compact ? 0 : Math.min(index, Math.max(0, count - 1));
  const card = deck.cards[current];
  const flipped = !compact && !!card && revealed === card.id;
  const turn = t(flipped ? 'Pokaż pytanie' : 'Pokaż odpowiedź', flipped ? 'Show question' : 'Show answer');
  const advance = (to: number) => { setIndex(to); setRevealed(undefined); };
  const flip = () => setRevealed(flipped ? undefined : card?.id);
  const tint = deck.tone === 'neutral' ? c.wash : colors[deck.tone] + '21';
  const face = card ? (flipped ? card.back : card.front) : t('Dodaj fiszkę', 'Add flashcard');

  return <View style={{
    width: '100%', maxWidth: 420, minHeight: compact ? 86 : 162, borderRadius: compact ? 14 : 22,
    overflow: 'hidden', backgroundColor: tint, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line,
  }}>
    {!!media.title && <Txt muted numberOfLines={1} style={{ marginTop: 13, marginHorizontal: 15,
      marginRight: edit ? 50 : 15, fontSize: 13, fontWeight: '600' }}>{media.title}</Txt>}
    <Pressable
      disabled={compact ? !open : !card && !edit}
      accessibilityRole={compact || card || edit ? 'button' : undefined}
      accessibilityLabel={card ? face : count === 0 && !edit ? t('Brak fiszek', 'No flashcards') : face}
      accessibilityHint={!compact && card ? turn : undefined}
      onPress={compact ? open : card ? flip : () => edit?.({ kind: 'card' })}
      style={({ pressed }) => ({
        flexGrow: 1, minHeight: compact ? 86 : 110, paddingHorizontal: 22,
        paddingVertical: edit && !media.title ? 36 : 20, justifyContent: 'center', opacity: pressed ? 0.65 : 1,
      })}>
      <Txt numberOfLines={compact ? 2 : undefined} muted={!card} style={{
        textAlign: 'center', fontSize: compact ? 16 : 22, fontWeight: '600', letterSpacing: -0.5,
      }}>
        {card || edit ? face : t('Brak fiszek', 'No flashcards')}
      </Txt>
    </Pressable>
    {!compact && card && <View style={[styles.row, { justifyContent: 'center', minHeight: 44, paddingHorizontal: 8 }]}>
      {count > 1 && <>
        <Action icon="chevron-back" label={t('Poprzednia fiszka', 'Previous flashcard')}
          disabled={current === 0} onPress={() => advance(current - 1)} size={16} color={c.dim} />
        <Txt muted style={{ fontSize: 12, fontVariant: ['tabular-nums'] }}>{current + 1} / {count}</Txt>
        <Action icon="chevron-forward" label={t('Następna fiszka', 'Next flashcard')}
          disabled={current + 1 === count} onPress={() => advance(current + 1)} size={16} color={c.dim} />
      </>}
      <Action icon="repeat-outline" label={turn} onPress={flip} size={19} color={c.dim}
        style={count > 1 ? { position: 'absolute', right: 7 } : undefined} />
    </View>}
    {edit && !compact && <Action icon="ellipsis-horizontal" label={t('Opcje fiszek', 'Flashcard options')}
      size={20} color={c.dim} style={{ position: 'absolute', right: 3, top: 0 }}
      onPress={() => edit({ kind: 'menu', card: card?.id })} />}
  </View>;
}

export function FlashcardEditor({ media, edit, update, choose, close, remove }: {
  media: Media; edit: DeckEdit; update: DeckChange; choose: (edit: DeckEdit) => void;
  close: () => void; remove: () => void;
}) {
  const { c, t } = useUI();
  const deck = useMemo(() => readDeck(media.text), [media.text]);
  const card = deck?.cards.find(card => card.id === edit.card);
  const [front, setFront] = useState(card?.front ?? '');
  const [back, setBack] = useState(card?.back ?? '');
  const [title, setTitle] = useState(media.title);
  const [tone, setTone] = useState<Tone>(deck?.tone ?? 'neutral');
  if (!deck || (edit.kind === 'card' && edit.card && !card)) {
    return <Sheet title={t('Fiszki', 'Flashcards')} close={close}>
      <Txt muted>{t('Ta zawartość jest już niedostępna.', 'This content is no longer available.')}</Txt>
    </Sheet>;
  }
  const done = t('Gotowe', 'Done');
  const confirmCardRemoval = (card: Card) => Alert.alert(t('Usunąć fiszkę?', 'Delete flashcard?'), undefined, [
    { text: t('Anuluj', 'Cancel'), style: 'cancel' },
    { text: t('Usuń', 'Delete'), style: 'destructive', onPress: () => {
      if (update(deck => ({ ...deck, cards: deck.cards.filter(item => item.id !== card.id) }))) close();
    } },
  ]);

  if (edit.kind === 'menu') return <Sheet title={t('Fiszki', 'Flashcards')} close={close}>
    <Row icon="add-outline" label={t('Dodaj fiszkę', 'Add flashcard')} disabled={deck.cards.length >= maxCards}
      onPress={() => choose({ kind: 'card' })} />
    {card && <Row icon="pencil-outline" label={t('Edytuj tę fiszkę', 'Edit this flashcard')}
      onPress={() => choose({ kind: 'card', card: card.id })} />}
    <Row icon="color-palette-outline" label={t('Wygląd', 'Appearance')} onPress={() => choose({ kind: 'appearance' })} />
    {card && <Row icon="remove-circle-outline" label={t('Usuń tę fiszkę', 'Delete this flashcard')} color={c.accent}
      onPress={() => confirmCardRemoval(card)} />}
    <Row icon="trash-outline" label={t('Usuń zestaw', 'Delete deck')} color={c.accent} onPress={remove} />
  </Sheet>;

  if (edit.kind === 'appearance') {
    const labels = {
      neutral: t('Neutralny', 'Neutral'), blue: t('Błękitny', 'Blue'),
      mint: t('Miętowy', 'Mint'), lilac: t('Liliowy', 'Lilac'),
    };
    return <Sheet title={t('Wygląd', 'Appearance')} close={close} footer={
      <Button label={done} solid disabled={!validTitle(title.trim())}
        onPress={() => { if (update(deck => ({ ...deck, tone }), title.trim())) close(); }} />
    }>
      <Field value={title} onChangeText={setTitle} maxLength={maxTitle}
        accessibilityLabel={t('Opcjonalny tytuł', 'Optional title')} placeholder={t('Opcjonalny tytuł', 'Optional title')} />
      <View style={styles.row}>
        {tones.map(value => <Action key={value} icon={tone === value ? 'checkmark' : 'ellipse'}
          label={labels[value]} color={value === 'neutral' ? c.dim : colors[value]}
          active={tone === value} onPress={() => setTone(value)} />)}
      </View>
    </Sheet>;
  }

  return <Sheet title={card ? t('Edytuj fiszkę', 'Edit flashcard') : t('Nowa fiszka', 'New flashcard')} close={close} footer={
    <Button label={done} solid disabled={!validSide(front.trim()) || !validSide(back.trim())}
      onPress={() => {
        const updated = { id: card?.id ?? randomUUID(), front: front.trim(), back: back.trim() };
        if (update(deck => ({
          ...deck, cards: card ? deck.cards.map(item => item.id === card.id ? updated : item) : [...deck.cards, updated],
        }))) close();
      }} />
  }>
    <Field autoFocus multiline value={front} onChangeText={setFront} maxLength={maxSide}
      accessibilityLabel={t('Pytanie', 'Question')} placeholder={t('Pytanie', 'Question')} />
    <Field multiline value={back} onChangeText={setBack} maxLength={maxSide}
      accessibilityLabel={t('Odpowiedź', 'Answer')} placeholder={t('Odpowiedź', 'Answer')} />
  </Sheet>;
}
