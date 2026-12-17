import { randomUUID } from 'expo-crypto';
import { useMemo, useRef, useState } from 'react';
import { Alert, FlatList, Pressable, ScrollView, StyleSheet, useWindowDimensions, View } from 'react-native';
import { DateSheet } from './Calendar';
import { canEditCanvas } from './canvasPlatform';
import { parseTag, tagText } from './dates';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { HeadingChoice } from './headingChoices';
import { HeadingPicker } from './HeadingPicker';
import type { HeadingLink } from './headingLinks';
import { moveCard, type Board, type Card, type Column } from './kanbanData';
import type { Media } from './model';
import { formatDatePill } from './richText';
import { Action, Button, Field, Icon, Layer, Row, Sheet, Txt, styles, useBack, useIPadLayout, useUI } from './ui';

export function BoardPreview({ board, compact, open }: { board: Board; compact?: boolean; open: () => void }) {
  const { c, t } = useUI();
  return <Pressable accessibilityRole="button" accessibilityLabel={t('Otwórz tablicę Kanban', 'Open Kanban board')} onPress={open}
    style={({ pressed }) => ({ borderRadius: 16, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line,
      backgroundColor: pressed ? c.wash : c.paper, gap: 9, padding: 11 })}>
    <View style={[styles.row, { gap: 10 }]}>
      <View style={[styles.center, { width: 35, height: 35, borderRadius: 10, backgroundColor: c.tint }]}>
        <Icon name="grid-outline" color={c.accent} size={18} />
      </View>
      <View style={styles.grow}>
        <Txt style={{ fontWeight: '700' }}>Kanban</Txt>
        {compact && <Txt muted numberOfLines={1} style={{ fontSize: 12 }}>
          {board.columns.slice(0, 3).map(column => `${column.title} · ${column.cards.length}`).join('    ')}
        </Txt>}
      </View>
      <Icon name="expand-outline" color={c.dim} size={16} />
    </View>
    {!compact && board.columns.length > 0 && <View style={[styles.row, { alignItems: 'stretch', gap: 6 }]}>
      {board.columns.slice(0, 3).map(column => <View key={column.id} style={[styles.grow, {
        minWidth: 0, borderRadius: 9, padding: 6, backgroundColor: c.wash, gap: 4,
      }]}>
        <View style={[styles.row, { gap: 3 }]}>
          <Txt numberOfLines={1} style={[styles.grow, { fontSize: 11, fontWeight: '600' }]}>{column.title}</Txt>
          <Txt muted style={{ fontSize: 11 }}>{column.cards.length}</Txt>
        </View>
        {column.cards[0] && <Txt muted numberOfLines={1} style={{ fontSize: 11, padding: 4, paddingHorizontal: 5,
          borderRadius: 5, overflow: 'hidden', backgroundColor: c.paper }}>{column.cards[0].text}</Txt>}
      </View>)}
    </View>}
  </Pressable>;
}

function CardSeparator() {
  return <View style={{ height: 8 }} />;
}

type Edit = { type: 'column'; column?: string } | { type: 'card' | 'move' | 'link' | 'date'; column: string; card?: string };

export function Kanban({ board, title, media, readOnly, close, update, choices, openHeading, openCanvas, remove }: {
  board: Board; title: string; media: Media[]; readOnly: boolean; close: () => void;
  update: (apply: (board: Board) => Board) => void; choices: (note: string, heading: string) => HeadingChoice[];
  openHeading: (link: HeadingLink) => void; openCanvas: (card: string, canvas?: Media) => void; remove: () => void;
}) {
  const { c, t, language } = useUI();
  const { width } = useWindowDimensions();
  const { expanded, usableWidth } = useIPadLayout();
  const { bottom } = useSafeAreaInsets();
  const tabletMaxWidth = 1200;
  const boardWidth = expanded ? Math.min(tabletMaxWidth, usableWidth) : width;
  const columnWidth = Math.min(344, boardWidth - 52);
  const columnGap = 12;
  const scroll = useRef<ScrollView>(null);
  const cardLists = useRef(new Map<string, FlatList<Card>>());
  const mediaById = useMemo(() => new Map(media.map(item => [item.id, item])), [media]);
  const addedCard = useRef<{ column: string; id: string } | undefined>(undefined);
  const [active, setActive] = useState(0);
  const [boardOptions, setBoardOptions] = useState(false);
  const canRemoveBoard = canEditCanvas || !board.columns.some(column => column.cards.some(card => card.canvasId));
  const [edit, setEdit] = useState<Edit>();
  const [value, setValue] = useState('');
  const [preview, setPreview] = useState<HeadingChoice>();
  const editingColumn = board.columns.find(column => column.id === edit?.column);
  const editingCard = edit && 'card' in edit ? editingColumn?.cards.find(card => card.id === edit.card) : undefined;
  const closeEdit = () => setEdit(undefined);
  useBack(boardOptions ? () => setBoardOptions(false) : edit ? closeEdit : close);

  const begin = (edit: Edit, value = '') => {
    setValue(value);
    setPreview(undefined);
    setEdit(edit);
  };
  const updateCard = (id: string, apply: (card: Card) => Card | undefined) => update(current => ({
    columns: current.columns.map(column => ({ ...column, cards: column.cards.flatMap(card => {
      if (card.id !== id) return [card];
      const next = apply(card);
      return next ? [next] : [];
    }) })),
  }));
  const seek = (index: number) => {
    setActive(index);
    scroll.current?.scrollTo({ x: (columnWidth + columnGap) * index, animated: true });
  };
  const save = () => {
    const text = value.trim();
    if (!edit || (edit.type !== 'card' && edit.type !== 'column')) return;
    if (!text && (edit.type === 'column' || !edit.card)) return;
    if (edit.type === 'column') {
      const item: Column = { id: randomUUID(), title: text, cards: [] };
      update(current => ({ columns: edit.column
        ? current.columns.map(column => column.id === edit.column ? { ...column, title: text } : column)
        : [...current.columns, item] }));
      if (!edit.column) requestAnimationFrame(() => seek(board.columns.length));
    } else if (edit.card) {
      updateCard(edit.card, card => ({ ...card, text }));
    } else {
      const card: Card = { id: randomUUID(), text, links: [] };
      addedCard.current = { column: edit.column, id: card.id };
      update(current => ({ columns: current.columns.map(column => column.id === edit.column
        ? { ...column, cards: [...column.cards, card] } : column) }));
    }
    closeEdit();
  };
  const searchResults = useMemo(() => {
    if (edit?.type !== 'link') return [];
    const query = value.trim().replace(/^[@#]/, '');
    const colon = query.indexOf(':');
    return colon < 0 ? choices('', query) : choices(query.slice(0, colon), query.slice(colon + 1));
  }, [edit?.type, value, choices]);
  const pick = (choice: HeadingChoice) => {
    if (!editingCard) return;
    updateCard(editingCard.id, card => card.links.some(link => sameLink(link, choice.link)) ? card
      : { ...card, links: [...card.links, choice.link] });
    closeEdit();
  };
  const moveColumn = (direction: number) => {
    if (!editingColumn) return;
    update(current => {
      const columns = [...current.columns];
      const index = columns.findIndex(column => column.id === editingColumn.id);
      if (index < 0 || !columns[index + direction]) return current;
      [columns[index], columns[index + direction]] = [columns[index + direction], columns[index]];
      return { columns };
    });
  };
  const move = (column: string, index?: number) => {
    if (!editingColumn || !editingCard) return;
    update(current => moveCard(current, editingColumn.id, editingCard.id, column, index));
    closeEdit();
    seek(board.columns.findIndex(item => item.id === column));
  };
  const confirmRemove = (label: string, apply: () => void) => Alert.alert(label, undefined, [
    { text: t('Anuluj', 'Cancel'), style: 'cancel' },
    { text: t('Usuń', 'Delete'), style: 'destructive', onPress: apply },
  ]);
  const editIndex = editingColumn ? board.columns.indexOf(editingColumn) : -1;
  const cardIndex = editingColumn && editingCard ? editingColumn.cards.indexOf(editingCard) : -1;

  const cardEditor = (adding: boolean) => <View style={{ backgroundColor: c.sheet,
    borderRadius: 16, borderWidth: 1, borderColor: c.accent, padding: 8, gap: 4 }}>
    <Field autoFocus multiline accessibilityLabel={t('Treść karty', 'Card text')}
      value={value} onChangeText={setValue} maxLength={4000} placeholder={t('Treść karty…', 'Card text…')}
      style={{ minHeight: 55, maxHeight: 132, borderWidth: 0, backgroundColor: c.sheet, textAlignVertical: 'top' }} />
    <View style={[styles.row, { justifyContent: 'flex-end', gap: 6 }]}>
      <Button quiet label={t('Anuluj', 'Cancel')} onPress={closeEdit} />
      <Button solid label={adding ? t('Dodaj', 'Add') : t('Zapisz', 'Save')} onPress={save}
        disabled={adding && !value.trim()} />
    </View>
  </View>;

  return <Layer keyboard={edit?.type === 'card'} tabletMaxWidth={tabletMaxWidth}>
    <View style={[styles.row, { minHeight: 60, paddingHorizontal: 10, gap: 4 }]}>
      <Action icon="chevron-back" color={c.accent} label={t('Wróć do notatki', 'Back to note')} onPress={close} />
      <Txt accessibilityRole="header" numberOfLines={1} style={[styles.heading, styles.grow, { fontSize: 22 }]}>
        {title.trim() || 'Kanban'}
      </Txt>
      {!readOnly && <>
        <Action icon="add" color={c.accent} label={t('Dodaj kolumnę', 'Add column')} onPress={() => begin({ type: 'column' })} />
        {canRemoveBoard && <Action icon="ellipsis-horizontal" size={19} color={c.dim} label={t('Opcje tablicy', 'Board options')}
          onPress={() => { closeEdit(); setBoardOptions(true); }} />}
      </>}
    </View>
    {board.columns.length > 1 && <View style={{ flexShrink: 0 }}>
      <ScrollView horizontal keyboardShouldPersistTaps="handled" showsHorizontalScrollIndicator={false}
        contentContainerStyle={{ paddingHorizontal: 16, gap: 8 }}>
        {board.columns.map((column, i) => <Pressable key={column.id} onPress={() => seek(i)} accessibilityRole="tab"
          accessibilityState={{ selected: active === i }} style={[styles.center, { minHeight: 44, maxWidth: 174,
            paddingHorizontal: 14, borderRadius: 22, backgroundColor: active === i ? c.tint : c.wash }]}>
          <Txt numberOfLines={1} muted={active !== i} style={{ fontSize: 13, fontWeight: '600', color: active === i ? c.accent : c.dim }}>{column.title}</Txt>
        </Pressable>)}
      </ScrollView>
    </View>}
    <ScrollView horizontal ref={scroll} snapToInterval={columnWidth + columnGap} decelerationRate="fast"
      keyboardShouldPersistTaps="handled"
      onMomentumScrollEnd={e => setActive(Math.max(0, Math.min(board.columns.length - 1, Math.round(e.nativeEvent.contentOffset.x / (columnWidth + columnGap)))))}
      showsHorizontalScrollIndicator={false} style={styles.grow}
      contentContainerStyle={{ paddingLeft: 16, paddingRight: Math.max(16, boardWidth - columnWidth - 16), paddingTop: 14,
        paddingBottom: edit?.type === 'card' ? 8 : Math.max(14, bottom), gap: columnGap }}>
      {board.columns.map(column => <View key={column.id} style={{ width: columnWidth, borderRadius: 22,
        backgroundColor: c.wash, overflow: 'hidden' }}>
        <View style={[styles.row, { paddingLeft: 16, paddingRight: 6, minHeight: 56, gap: 8 }]}>
          <Txt accessibilityRole="header" numberOfLines={1} style={[styles.grow, { fontSize: 17, fontWeight: '700' }]}>{column.title}</Txt>
          <Txt muted style={{ fontSize: 13, fontVariant: ['tabular-nums'] }}>{column.cards.length}</Txt>
          {!readOnly && <Action label={t('Opcje kolumny', 'Column options')} icon="ellipsis-horizontal" size={18} color={c.dim}
            onPress={() => begin({ type: 'column', column: column.id }, column.title)} />}
        </View>
        <FlatList nestedScrollEnabled keyboardShouldPersistTaps="handled" style={styles.grow}
          data={column.cards}
          keyExtractor={card => card.id}
          initialNumToRender={8}
          maxToRenderPerBatch={8}
          windowSize={5}
          removeClippedSubviews={false}
          ItemSeparatorComponent={CardSeparator}
          ref={node => { if (node) cardLists.current.set(column.id, node); else cardLists.current.delete(column.id); }}
          onContentSizeChange={() => {
            if (addedCard.current?.column === column.id && column.cards.at(-1)?.id === addedCard.current.id) {
              addedCard.current = undefined;
              cardLists.current.get(column.id)?.scrollToEnd({ animated: true });
            }
          }}
          contentContainerStyle={{ paddingHorizontal: 10, paddingBottom: 8 }}
          renderItem={({ item: card }) => {
            const canvas = card.canvasId && mediaById.get(card.canvasId);
            const date = card.dateTag ? parseTag(card.dateTag) : undefined;
            if (edit?.type === 'card' && edit.card === card.id && !readOnly) {
              return <View key={card.id}>{cardEditor(false)}</View>;
            }
            return <View key={card.id} style={{ paddingLeft: 10, paddingRight: 2, paddingBottom: 4,
              backgroundColor: c.sheet, borderWidth: StyleSheet.hairlineWidth,
              borderColor: c.line, borderRadius: 15 }}>
              <View style={[styles.row, { alignItems: 'flex-start' }]}>
                <Pressable style={[styles.grow, { paddingHorizontal: 4, paddingVertical: 10 }]} disabled={readOnly}
                  accessibilityRole={readOnly ? undefined : 'button'} onPress={() => begin({ type: 'card', column: column.id, card: card.id }, card.text)}
                  onLongPress={() => begin({ type: 'move', column: column.id, card: card.id })}>
                  <Txt style={{ lineHeight: 22 }}>{card.text || t('Karta', 'Card')}</Txt>
                </Pressable>
                {!readOnly && <Action icon="ellipsis-horizontal" size={17} color={c.dim} label={t('Opcje karty', 'Card options')}
                  onPress={() => begin({ type: 'move', column: column.id, card: card.id })} />}
              </View>
              {(card.links.length > 0 || !!canvas || !!date) && <View style={[styles.row, { flexWrap: 'wrap', gap: 4, paddingHorizontal: 2 }]}>
                {date && <Chip date label={formatDatePill(date, language).trim()}
                  onPress={readOnly ? undefined : () => begin({ type: 'date', column: column.id, card: card.id })} />}
                {card.links.map(link => <Chip key={JSON.stringify(link)} label={link.heading} onPress={() => openHeading(link)} />)}
                {!!canvas && <Chip canvas label={canvas.title || 'Canvas'} onPress={() => openCanvas(card.id, canvas)} />}
              </View>}
            </View>;
          }}
        />
        {!readOnly && <View style={{ paddingHorizontal: 10, paddingBottom: 10 }}>
          {edit?.type === 'card' && edit.column === column.id && !edit.card ? cardEditor(true)
            : <Button icon="add" label={t('Dodaj kartę', 'Add card')} onPress={() => begin({ type: 'card', column: column.id })}
                style={{ justifyContent: 'flex-start', paddingHorizontal: 13, backgroundColor: c.sheet }} />}
        </View>}
      </View>)}
    </ScrollView>
    {boardOptions && <Sheet title={t('Tablica', 'Board')} close={() => setBoardOptions(false)}>
      {canRemoveBoard &&
        <Row icon="trash-outline" color={c.accent} label={t('Usuń tablicę', 'Delete board')}
          onPress={() => confirmRemove(t('Usunąć tablicę?', 'Delete board?'), remove)} />}
    </Sheet>}
    {!readOnly && edit?.type === 'date' && editingCard && <DateSheet
      value={editingCard.dateTag ? parseTag(editingCard.dateTag) : undefined} close={closeEdit}
      apply={tag => {
        updateCard(editingCard.id, card => ({ ...card, dateTag: tag ? tagText(tag) : undefined }));
        closeEdit();
      }} />}
    {edit && edit.type !== 'card' && edit.type !== 'date' && <Sheet title={edit.type === 'column' ? t('Kolumna', 'Column') : edit.type === 'link' ? t('Link do nagłówka', 'Heading link') : t('Karta', 'Card')}
      close={closeEdit}
      footer={edit.type === 'column'
        ? <Button solid label={t('Zapisz', 'Save')} onPress={save} disabled={!value.trim()} />
        : undefined}>
      {edit.type !== 'move' && <Field value={value} onChangeText={setValue} autoFocus
        maxLength={140} placeholder={edit.type === 'column' ? t('Nazwa kolumny', 'Column name')
          : t('Nagłówek lub Notatka: nagłówek', 'Heading or Note: heading')}
        onSubmitEditing={edit.type === 'column' ? save : undefined} />}
      {edit.type === 'column' && editingColumn && <>
        <View style={[styles.row, { gap: 6 }]}>
          <Action icon="arrow-back" label={t('Przesuń w lewo', 'Move left')} disabled={editIndex <= 0} onPress={() => moveColumn(-1)} />
          <Action icon="arrow-forward" label={t('Przesuń w prawo', 'Move right')} disabled={editIndex >= board.columns.length - 1} onPress={() => moveColumn(1)} />
          <View style={styles.grow} />
          {(canEditCanvas || !editingColumn.cards.some(card => card.canvasId)) &&
            <Action icon="trash-outline" color={c.accent} label={t('Usuń kolumnę', 'Delete column')} onPress={() =>
            confirmRemove(t('Usunąć kolumnę i jej karty?', 'Delete column and its cards?'), () => {
              update(current => ({ columns: current.columns.filter(column => column.id !== editingColumn.id) }));
              closeEdit();
              seek(Math.max(0, editIndex - 1));
            })} />}
        </View>
      </>}
      {edit.type === 'link' && editingCard && (canEditCanvas || !editingCard.canvasId) && <>
        {editingCard.links.map(link => <Row key={JSON.stringify(link)} icon="close-circle-outline" label={link.heading}
          onPress={() => updateCard(editingCard.id, card => ({ ...card, links: card.links.filter(item => !sameLink(item, link)) }))} />)}
        {searchResults.length ? <HeadingPicker choices={searchResults} withContext preview={searchResults.find(item => sameLink(item.link, preview?.link)) ?? searchResults[0]}
          onPreview={setPreview} select={pick} /> : <Txt muted>{t('Brak pasujących nagłówków', 'No matching headings')}</Txt>}
      </>}
      {edit.type === 'move' && editingColumn && editingCard && <>
        <Row icon="calendar-outline" label={editingCard.dateTag ? t('Zmień datę', 'Edit date') : t('Dodaj datę', 'Add date')}
          onPress={() => begin({ type: 'date', column: editingColumn.id, card: editingCard.id })} />
        <Row icon="link-outline" label={t('Link do nagłówka', 'Heading link')}
          onPress={() => begin({ type: 'link', column: editingColumn.id, card: editingCard.id })} />
        {canEditCanvas && (!editingCard.canvasId ? <Row icon="pencil-outline" label="Canvas" onPress={() => { closeEdit(); openCanvas(editingCard.id); }} />
          : <Row icon="close-circle-outline" label={t('Usuń canvas', 'Remove canvas')}
            onPress={() => confirmRemove(t('Usunąć canvas z karty?', 'Remove canvas from card?'), () => {
              updateCard(editingCard.id, card => ({ ...card, canvasId: undefined })); closeEdit();
            })} />)}
        <View style={[styles.row, { gap: 8 }]}>
          <Button quiet icon="arrow-up-outline" label={t('W górę', 'Move up')} disabled={cardIndex <= 0} onPress={() => move(editingColumn.id, cardIndex - 1)} />
          <Button quiet icon="arrow-down-outline" label={t('W dół', 'Move down')} disabled={cardIndex >= editingColumn.cards.length - 1}
            onPress={() => move(editingColumn.id, cardIndex + 1)} />
        </View>
        {board.columns.filter(column => column.id !== editingColumn.id).map(column => <Row key={column.id}
          icon="arrow-forward-outline" label={column.title} onPress={() => move(column.id)} />)}
        <Row icon="trash-outline" color={c.accent} label={t('Usuń kartę', 'Delete card')}
          onPress={() => confirmRemove(t('Usunąć kartę?', 'Delete card?'), () => { updateCard(editingCard.id, () => undefined); closeEdit(); })} />
      </>}
    </Sheet>}
  </Layer>;
}

function sameLink(a: HeadingLink, b?: HeadingLink) {
  return a.noteId === b?.noteId && a.occurrence === b.occurrence && a.heading === b.heading;
}

function Chip({ label, canvas, date, onPress }: { label: string; canvas?: boolean; date?: boolean; onPress?: () => void }) {
  const { c } = useUI();
  return <Pressable accessibilityRole={!onPress ? undefined : canvas || date ? 'button' : 'link'} onPress={onPress} disabled={!onPress}
    style={[styles.row, { minHeight: 36, maxWidth: '100%', paddingHorizontal: 7, gap: 4, borderRadius: 8 }]}>
    <View pointerEvents="none" style={[styles.row, { maxWidth: '100%', backgroundColor: canvas ? c.wash : c.tint,
      borderRadius: 7, minHeight: 24, paddingHorizontal: 6, gap: 4 }]}>
      <Icon name={canvas ? 'pencil-outline' : date ? 'calendar-outline' : 'arrow-up-outline'} size={12} color={canvas ? c.dim : c.accent} />
      <Txt numberOfLines={1} style={{ flexShrink: 1, fontSize: 12, color: canvas ? c.copy : c.accent }}>{label}</Txt>
    </View>
  </Pressable>;
}
