import { useContext, useEffect, useMemo, useRef, useState } from 'react';
import { Alert, FlatList, Keyboard, Pressable, ScrollView, TextInput, View } from 'react-native';
import { Playback, Recorder } from './Audio';
import { DateSheet } from './Calendar';
import { tagText, type Tag } from './dates';
import { AlbumSheet, MediaBlock, type ShowStory } from './Media';
import { maxBytes, mediaBytes, saveCommand, type Book, type Draft, type Media, type Mutate, type Note } from './model';
import { Paragraph } from './NoteView';
import { caret, continueList, format, insert, insertBlock, mediaPattern, spans, toggleTask, type Format, type Range } from './text';
import { Action, Button, Field, Icon, Layer, Sheet, Txt, styles, useBack, useUI } from './ui';

export type Session = {
  draft: Draft;
  original?: Note;
  line?: number;
  column?: number;
};

type Block = { index: number; count: number };
type Target = Block & { selection: Range };
type Tool = { type: 'date'; target: Target; tag?: Tag } | { type: 'album'; album?: Media; target: Target }
  | { type: 'audio'; target: Target } | { type: 'emoji' };

const emojis = ['🌿', '✍️', '💡', '🧑‍💻', '🎧', '✨', '☕', '🍊', '🥐', '📚', '🗺️', '✈️', '🎨', '🌙', '☀️', '💛', '🏠', '🐾'];

export function Editor({ remote, acknowledge, session, book, otherBytes, change, mutate, close, showStory }: {
  remote?: Note; acknowledge: (sent: Session, remote: Note) => void;
  session: Session; book: Book; otherBytes: number; change: (draft: Draft) => void; mutate: Mutate; close: (saved?: string) => void; showStory: ShowStory;
}) {
  const { t, c } = useUI();
  const { select } = useContext(Playback);
  const { draft, original } = session;
  const [editing, setEditing] = useState<Block>();
  const [tool, setTool] = useState<Tool>();
  const [finishPending, setFinishPending] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState(false);
  const [highlight, setHighlight] = useState(session.line);
  const jumped = useRef(false);
  const retryScroll = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const targetIndex = useRef<number | undefined>(undefined);
  const attempts = useRef(0);
  useEffect(() => () => clearTimeout(retryScroll.current), []);
  const scroll = useRef<FlatList<string>>(null);
  const input = useRef<TextInput>(null);
  const selection = useRef<Range>(caret(0));
  const lines = useMemo(() => draft.body.split('\n'), [draft.body]);
  const mediaById = useMemo(() => new Map(draft.media.map(m => [m.id,m])), [draft.media]);
  const content = ({ index, count }: Block) => lines.slice(index, index + count).join('\n');
  const readOnly = book.readOnly || saving;
  const dirty = original
    ? draft.title !== original.title || draft.body !== original.body || draft.emoji !== original.emoji || draft.media !== original.media
    : !!(draft.title.trim() || draft.body.trim() || draft.media.length);
  const available = maxBytes - otherBytes - mediaBytes(draft.media);

  const writing = useRef<Promise<void> | undefined>(undefined);
  const latest = useRef(session);
  latest.current = session;
  const live = !!original && book.connected;
  useEffect(() => {
    if (live && !dirty && !writing.current && remote && (remote.revision !== original?.revision || remote.id !== original?.id)) {
      if (remote.body !== draft.body && editing && remote.body.split('\n')[editing.index] !== lines[editing.index]) setEditing(undefined);
      acknowledge(session, remote);
    }
  }, [live, dirty, remote, original, draft, session, acknowledge]);
  useEffect(() => {
    if (!live || !dirty || saving || book.readOnly || saveError) return;
    const timer = setInterval(() => {
      if (writing.current) return;
      const sent = latest.current;
      writing.current = (async () => {
        const result = await mutate(saveCommand(sent.draft, sent.original));
        const updated = result?.notes.find(n => n.id === (result.createdId ?? sent.draft.id));
        if (updated) {
          if (updated.body !== sent.draft.body && latest.current.draft === sent.draft) {
            setEditing(block => block && updated.body.split('\n')[block.index] === sent.draft.body.split('\n')[block.index] ? block : undefined);
          }
          acknowledge(sent, updated);
        } else setSaveError(true);
      })().finally(() => { writing.current = undefined; });
    }, 700);
    return () => clearInterval(timer);
  }, [live, dirty, saving, book.readOnly, saveError, mutate, acknowledge]);

  function patch(fields: Partial<Draft>) {
    if (!readOnly) { setSaveError(false); change({ ...draft, ...fields }); }
  }
  function replace(block: Block, text: string, media = draft.media) {
    const next = [...lines];
    next.splice(block.index, block.count, text);
    patch({ body: next.join('\n'), media });
  }
  const targetLine = Math.max(0, Math.min(lines.length - 1, (highlight ?? 0) - 1));
  function jumpToHit() {
    if (!highlight || jumped.current) return;
    seekLine(targetLine);
  }
  function seekLine(index:number) {
    targetIndex.current = index;
    scroll.current?.scrollToIndex({index,animated:false,viewPosition:0.25});
  }
  function stopSeeking() {
    targetIndex.current = undefined;
    clearTimeout(retryScroll.current);
    attempts.current = 0;
  }
  function endEdit() {
    Keyboard.dismiss();
    setEditing(undefined);
  }
  function begin(index: number, pos = lines[index].length) {
    if (readOnly) return;
    if (mediaPattern.test(lines[index]) && index === lines.length - 1) {
      patch({ body: `${draft.body}\n` });
      begin(index + 1, 0);
      return;
    }
    setHighlight(undefined);
    selection.current = caret(pos);
    setEditing({ index, count: 1 });
    requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelection(pos, pos);
    });
  }
  function target(): Target {
    if (editing) return { ...editing, selection: selection.current };
    const index = lines.length - 1;
    if (mediaPattern.test(lines[index])) return { index: lines.length, count: 0, selection: caret(0) };
    return { index, count: 1, selection: caret(lines[index].length) };
  }
  function openTool(next: Tool) {
    select();
    endEdit();
    setTool(next);
  }
  function closeTool() {
    select();
    setTool(undefined);
  }
  function mark(style: Format) {
    const block = target();
    const next = format(content(block), block.selection, style);
    replace(block, next.text);
    setEditing({ index: block.index, count: next.text.split('\n').length });
    selection.current = next.selection;
    requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelection(next.selection.start, next.selection.end);
    });
  }
  function chooseDate() {
    const block = target();
    const token = spans(content(block)).find(s => s.tag && s.start <= block.selection.start && s.end >= block.selection.end);
    if (token) block.selection = { start: token.start, end: token.end };
    openTool({ type: 'date', target: block, tag: token?.tag });
  }
  function applyDate(tag?: Tag) {
    if (tool?.type !== 'date') return;
    const block = tool.target;
    const old = content(block);
    const before = old.slice(0, block.selection.start);
    const value = tag ? `${!tool.tag && before && !/\s$/.test(before) ? ' ' : ''}${tagText(tag)}` : '';
    replace(block, insert(old, block.selection, value).text);
    closeTool();
  }
  function addMedia(media: Media) {
    if (tool?.type !== 'audio' && tool?.type !== 'album') return;
    if (tool.type === 'album' && tool.album) {
      patch({ media: draft.media.map(item => item.id === media.id ? media : item) });
    } else {
      const block = tool.target;
      replace(block, insertBlock(content(block), block.selection, media.id).text, [...draft.media, media]);
    }
    closeTool();
  }
  function removeMedia(media: Media) {
    Alert.alert(t('Usunąć załącznik?', 'Delete attachment?'), media.title, [
      { text: t('Anuluj', 'Cancel'), style: 'cancel' },
      { text: t('Usuń', 'Delete'), style: 'destructive', onPress: () => {
        endEdit();
        patch({ media: draft.media.filter(m => m.id !== media.id), body: lines.filter(line => line !== `!{${media.id}}`).join('\n') });
      } },
    ]);
  }

  async function done(asCopy = false) {
    if (saving) return;
    if (writing.current) { await writing.current; setFinishPending(true); return; }
    endEdit();
    if (!dirty || book.readOnly) return close();
    setSaving(true);
    const value = asCopy && original && !original.hidden
      ? { ...draft, id: undefined, revision: undefined, title: `${draft.title} · ${t('kopia', 'copy')}` }
      : draft;
    const result = await mutate(saveCommand(value,asCopy ? undefined : original));
    if (result) close(result.createdId);
    else {
      setSaving(false);
      setSaveError(true);
    }
  }
  useEffect(() => {
    if (finishPending) { setFinishPending(false); void done(); }
  }, [finishPending]);
  useBack(() => { if (tool) closeTool(); else void done(); });
  function discard() {
    Alert.alert(t('Odrzucić zmiany?', 'Discard changes?'), undefined, [
      { text: t('Wróć do edycji', 'Keep editing'), style: 'cancel' },
      { text: t('Odrzuć', 'Discard'), style: 'destructive', onPress: () => close() },
    ]);
  }

  return <Layer keyboard={!tool}>
    <View style={[styles.row, { paddingHorizontal: 10, minHeight: 52, gap: 4 }]}>
      <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={() => done()} disabled={saving} />
      <Icon name={original?.hidden ? 'lock-closed' : 'book'} size={16} color={book.color} />
      <Txt muted numberOfLines={1} style={[styles.grow, styles.small]}>{book.name}{live && !book.readOnly ? t(" · Autozapis"," · Autosave") : ""}</Txt>
      {dirty && !book.readOnly && <Action label={t('Odrzuć zmiany', 'Discard changes')} icon="arrow-undo-outline" disabled={saving} onPress={discard} />}
      <Button label={saving ? t('Zapisuję…', 'Saving…') : t('Gotowe', 'Done')} onPress={() => done()} disabled={saving} />
    </View>
    {saveError && original && !original.hidden && <Button icon="copy-outline" disabled={saving}
      label={t('Zapisz zmiany jako nową notatkę', 'Save changes as a new note')} active onPress={() => done(true)} />}
    <FlatList ref={scroll} data={lines} initialNumToRender={12} maxToRenderPerBatch={8} windowSize={7}
      onContentSizeChange={jumpToHit} onScrollBeginDrag={() => { jumped.current=true; stopSeeking(); }} onScrollToIndexFailed={({index,averageItemLength}) => {
        clearTimeout(retryScroll.current);
        if (attempts.current++ >= 8) return;
        scroll.current?.scrollToOffset({offset: Math.max(0,index*averageItemLength), animated:false});
        retryScroll.current=setTimeout(() => { if(targetIndex.current===index) seekLine(index); },90);
      }} keyboardShouldPersistTaps="handled" keyboardDismissMode="interactive"
      contentContainerStyle={{ paddingHorizontal: 22, paddingTop: 14, paddingBottom: 48 }} ListHeaderComponent={
      <View style={[styles.row, { marginBottom: 20, alignItems: 'flex-start', backgroundColor: highlight === 0 ? c.tint : undefined }]}>
        <Pressable accessibilityRole="button" accessibilityLabel={t('Zmień emoji', 'Change emoji')} disabled={readOnly}
          style={[styles.center, { height: 46, minWidth: 36 }]} onPress={() => openTool({ type: 'emoji' })}>
          {draft.emoji ? <Txt style={{ fontSize: 32 }}>{draft.emoji}</Txt> : <Icon name="happy-outline" color={c.dim} size={30} />}
        </Pressable>
        <TextInput style={[styles.title, styles.grow, { color: c.ink, paddingVertical: 3 }]} placeholderTextColor={c.dim}
          selectionColor={c.accent} value={draft.title} placeholder={t('Tytuł', 'Title')} autoFocus={!original} editable={!readOnly}
          multiline submitBehavior="submit" onChangeText={title => patch({ title: title.replace(/\n/g, ' ') })}
          onFocus={() => { setEditing(undefined); setHighlight(undefined); }}
          onSubmitEditing={() => {stopSeeking(); seekLine(lines.length-1); begin(lines.length-1);}} />
      </View>}
      renderItem={({item:line,index}) => {
        if (editing && index > editing.index && index < editing.index + editing.count) return null;
        const mediaId = mediaPattern.exec(line)?.[1];
        const media = mediaId && mediaById.get(mediaId);
        return <View key={index} onLayout={() => { if (highlight && targetLine === index && !jumped.current) { jumpToHit(); jumped.current = true; } }}
          style={{ backgroundColor: highlight === index + 1 ? c.tint : undefined, borderRadius: 6, marginVertical: media ? 10 : 2 }}>
          {editing?.index === index ? <TextInput ref={input} editable={!readOnly} autoFocus multiline scrollEnabled={false}
            value={content(editing)} selectionColor={c.accent} placeholderTextColor={c.dim} placeholder={t('Zapisz myśl…', 'Start writing…')}
            style={{ color: c.ink, lineHeight: 27, fontSize: 18, padding: 0, minHeight: 30, textAlignVertical: 'top' }}
            onChangeText={typed => {
              const text = continueList(content(editing), typed);
              replace(editing, text);
              setEditing({ index, count: text.split('\n').length });
              if (text !== typed) {
                selection.current = caret(text.length);
                requestAnimationFrame(() => input.current?.setSelection(text.length, text.length));
              }
            }}
            onSelectionChange={e => { selection.current = e.nativeEvent.selection; }}
            onKeyPress={e => {
              if (e.nativeEvent.key !== 'Backspace' || index < 1 || content(editing) || mediaPattern.test(lines[index - 1])) return;
              patch({ body: lines.filter((_, i) => i !== index).join('\n') });
              begin(index - 1);
            }} />
            : media ? <>
              <MediaBlock block={media} showStory={showStory} note={original} />
              {!readOnly && <View style={[styles.row, { justifyContent: 'flex-end' }]}>
                {media.kind === 'album' && <Button icon="pencil-outline" quiet label={t('Edytuj album', 'Edit album')}
                  onPress={() => openTool({ type: 'album', album: media, target: target() })} />}
                <Action icon="trash-outline" label={t('Usuń załącznik', 'Remove attachment')} onPress={() => removeMedia(media)} color={c.dim} />
              </View>}
            </> : !draft.body && !readOnly
              ? <Pressable style={{ minHeight: 36 }} onPress={() => begin(index)}><Txt muted style={{ fontSize: 18 }}>{t('Zapisz myśl…', 'Start writing…')}</Txt></Pressable>
              : <Paragraph line={line} selectedTag={highlight === index + 1 ? session.column : undefined} press={readOnly ? undefined : () => begin(index)}
                toggle={readOnly ? undefined : () => patch({ body: toggleTask(draft.body, index) })}
                onDate={readOnly ? undefined : (tag, range) => openTool({ type: 'date', tag, target: { index, count: 1, selection: range } })} />}
        </View>;
      }}
      ListFooterComponent={!readOnly ? <Pressable style={{ minHeight: 140 }} accessibilityLabel={t('Dopisz tekst', 'Append text')} onPress={() => {
        const index = lines.length - 1;
        if (!lines[index]) begin(index);
        else {
          patch({ body: `${draft.body}\n` });
          begin(index + 1, 0);
        }
      }} /> : null}
    />
    {!book.readOnly && <View pointerEvents={saving ? 'none' : 'auto'} style={[styles.row, { borderTopColor: c.line, borderTopWidth: 1, paddingHorizontal: 8, gap: 2, paddingVertical: 4 }]}>
      <ScrollView horizontal keyboardShouldPersistTaps="always" showsHorizontalScrollIndicator={false} contentContainerStyle={styles.row}>
        {!editing && <Button label={t('Nagraj', 'Record')} icon="mic" active onPress={() => openTool({ type: 'audio', target: target() })} />}
        <Action icon="calendar-outline" label={t('Data', 'Date')} onPress={chooseDate} />
        <Action icon="images-outline" label={t('Album', 'Album')} onPress={() => openTool({ type: 'album', target: target() })} />
        {editing && <Action icon="mic-outline" label={t('Nagraj', 'Record')} onPress={() => openTool({ type: 'audio', target: target() })} />}
        <Action icon="checkmark-circle-outline" label={t('Zadanie', 'Task')} onPress={() => mark('- [ ] ')} />
        <Action icon="list" label={t('Lista', 'Bullets')} onPress={() => mark('- ')} />
        {(['**', '*', '~~', '## '] as const).map((v, i) =>
          <Pressable key={v} style={[styles.center, { height: 44, minWidth: 38 }]} accessibilityRole="button"
            accessibilityLabel={[t('Pogrubienie', 'Bold'), t('Kursywa', 'Italic'), t('Przekreślenie', 'Strike'), t('Nagłówek', 'Heading')][i]} onPress={() => mark(v)}>
            <Txt style={{ fontSize: 19, fontWeight: i === 0 || i === 3 ? '700' : '400', fontStyle: i === 1 ? 'italic' : undefined,
              textDecorationLine: i === 2 ? 'line-through' : undefined }}>{['B', 'I', 'S', 'H₂'][i]}</Txt>
          </Pressable>)}
      </ScrollView>
      {editing && <Action active icon="checkmark" label={t('Podgląd', 'Preview')} onPress={endEdit} />}
    </View>}
    {book.readOnly && <Txt muted style={{ textAlign: 'center', padding: 12 }}>{t('Tylko odczyt', 'Read only')}</Txt>}
    {tool?.type === 'date' && <DateSheet value={tool.tag} apply={applyDate} close={closeTool} />}
    {tool?.type === 'album' && <AlbumSheet album={tool.album} close={closeTool} apply={addMedia} limit={available + (tool.album ? mediaBytes([tool.album]) : 0)} />}
    {tool?.type === 'audio' && <Recorder close={closeTool} limit={available} add={addMedia} />}
    {tool?.type === 'emoji' && <Sheet title={t('Symbol notatki', 'Note symbol')} close={closeTool}>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap' }}>{emojis.map(emoji =>
        <Pressable key={emoji} onPress={() => { patch({ emoji }); closeTool(); }} style={[styles.center, { width: '16.66%', height: 52 }]}>
          <Txt style={{ fontSize: 30 }}>{emoji}</Txt>
        </Pressable>)}</View>
      <Field value={draft.emoji} placeholder={t('Własne emoji', 'Custom emoji')} onChangeText={emoji => patch({ emoji })} maxLength={16} />
      <Button label={t('Gotowe', 'Done')} onPress={closeTool} />
    </Sheet>}
  </Layer>;
}
