import { randomUUID } from 'expo-crypto';
import * as DocumentPicker from 'expo-document-picker';
import { memo, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  FlatList,
  Keyboard,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
  type NativeSyntheticEvent,
  type TextInputContentSizeChangeEventData,
  type TextInputKeyPressEventData,
  type TextInputSelectionChangeEventData,
  type TextStyle,
} from 'react-native';
import { Playback } from './Audio';
import { DateSheet } from './Calendar';
import type { Tag } from './dates';
import { readPdf } from './files';
import { AlbumSheet, MediaBlock, type ShowStory } from './Media';
import { maxBytes, mediaBytes, saveCommand, type AudioPolicy, type Book, type Draft, type Media, type Mutate, type Note } from './model';
import { execute, renderPdfPage } from './native';
import { Paragraph } from './NoteView';
import {
  applyDateToBlock,
  applyMultilineChange,
  applyVisibleEdit,
  cleanMarks,
  dateAtSelection,
  formatDatePill,
  insertRichTextAt,
  mapRawColumnToVisible,
  marksAtSelection,
  newBlockId,
  normalizeRuns,
  parseDocument,
  projectBlock,
  serializeBlock,
  serializeDocument,
  splitBlockOnEnter,
  toggleBlockKind,
  toggleInlineMark,
  type Mark,
  type Marks,
  type MediaDocBlock,
  type RichBlock,
  type TextBlock,
} from './richText';
import { caret, toggleTask, type Range } from './text';
import { Action, Button, Field, Icon, Layer, Sheet, Txt, styles, useBack, useUI } from './ui';
import { useVoiceCapture } from './VoiceCapture';

export type Session = {
  draft: Draft;
  original?: Note;
  line?: number;
  column?: number;
};

type BlockTarget = { blockId: string; selection: Range };
type Tool =
  | { type: 'date'; target: BlockTarget; tag?: Tag }
  | { type: 'album'; album?: Media; target: BlockTarget }
  | { type: 'emoji' };

const emojis = ['🌿', '✍️', '💡', '🧑‍💻', '🎧', '✨', '☕', '🍊', '🥐', '📚', '🗺️', '✈️', '🎨', '🌙', '☀️', '💛', '🏠', '🐾'];

type BlockRowProps = {
  block: RichBlock;
  index: number;
  isFirstText: boolean;
  isOnlyEmpty: boolean;
  readOnly: boolean;
  syncGen: number;
  highlighted: boolean;
  selectedDateStart?: number;
  media?: Media;
  original?: Note;
  showStory: ShowStory;
  registerInput: (id: string, node: TextInput | null) => void;
  registerRow: (id: string, node: View | null) => void;
  onFocusBlock: (id: string) => void;
  onSelectionChangeBlock: (id: string, selection: Range) => void;
  onChangeTextBlock: (id: string, text: string) => void;
  onSubmitBlock: (id: string) => void;
  onBackspaceBlock: (id: string) => void;
  onToggleTaskBlock: (id: string) => void;
  onGrowBlock: (id: string) => void;
  onRowLayout?: () => void;
  onOpenDateReadOnly?: (tag: Tag, range: Range) => void;
  onEditAlbum?: (media: Media) => void;
  onRemoveMedia?: (media: Media) => void;
  onConvertAudioToText?: (media: Media) => void;
  onSetAudioPolicy?: (media: Media, policy: AudioPolicy | null) => void;
};

const BlockRow = memo(function BlockRow({
  block,
  index,
  isFirstText,
  isOnlyEmpty,
  readOnly,
  syncGen,
  highlighted,
  selectedDateStart,
  media,
  original,
  showStory,
  registerInput,
  registerRow,
  onFocusBlock,
  onSelectionChangeBlock,
  onChangeTextBlock,
  onSubmitBlock,
  onBackspaceBlock,
  onToggleTaskBlock,
  onGrowBlock,
  onRowLayout,
  onOpenDateReadOnly,
  onEditAlbum,
  onRemoveMedia,
  onConvertAudioToText,
  onSetAudioPolicy,
}: BlockRowProps) {
  const { c, t, language } = useUI();
  const lastHeightRef = useRef(0);

  if (block.type === 'media') {
    if (!media) return null;
    return (
      <View
        ref={node => registerRow(block.id, node)}
        onLayout={onRowLayout}
        style={{ marginVertical: 10, backgroundColor: highlighted ? c.tint : undefined, borderRadius: 12 }}>
        <MediaBlock
          block={media}
          showStory={showStory}
          note={original}
          writable={!readOnly}
          onConvertAudioToText={!readOnly && onConvertAudioToText ? () => onConvertAudioToText(media) : undefined}
          onSetAudioPolicy={!readOnly && onSetAudioPolicy ? policy => onSetAudioPolicy(media, policy) : undefined}
        />
        {!readOnly && media.kind !== 'sheet' && (
          <View style={[styles.row, { justifyContent: 'flex-end', marginTop: 4 }]}>
            {media.kind === 'album' && onEditAlbum && (
              <Button icon="pencil-outline" quiet label={t('Edytuj album', 'Edit album')} onPress={() => onEditAlbum(media)} />
            )}
            {onRemoveMedia && (
              <Action icon="trash-outline" label={t('Usuń załącznik', 'Remove attachment')} onPress={() => onRemoveMedia(media)} color={c.dim} />
            )}
          </View>
        )}
      </View>
    );
  }

  if (readOnly) {
    return (
      <View
        ref={node => registerRow(block.id, node)}
        onLayout={onRowLayout}
        style={{ backgroundColor: highlighted ? c.tint : undefined, borderRadius: 6, marginVertical: 2 }}>
        <Paragraph
          line={serializeBlock(block)}
          selectedTag={selectedDateStart}
          onDate={onOpenDateReadOnly}
        />
      </View>
    );
  }

  const isHeading = block.kind === 'heading';
  const isBullet = block.kind === 'bullet';
  const isTask = block.kind === 'task';
  const done = isTask && !!block.checked;
  const { spans } = projectBlock(block.runs, language);

  const baseTextStyle: TextStyle = {
    color: done ? c.dim : c.ink,
    fontSize: isHeading ? 22 : 18,
    lineHeight: isHeading ? 30 : 27,
    fontWeight: isHeading ? '700' : '400',
    letterSpacing: isHeading ? -0.4 : -0.2,
    textDecorationLine: done ? 'line-through' : 'none',
  };

  const handleSelectionChange = (e: NativeSyntheticEvent<TextInputSelectionChangeEventData>) => {
    onSelectionChangeBlock(block.id, e.nativeEvent.selection);
  };

  const handleKeyPress = (e: NativeSyntheticEvent<TextInputKeyPressEventData>) => {
    if (e.nativeEvent.key === 'Backspace') {
      onBackspaceBlock(block.id);
    }
  };

  const handleContentSizeChange = (e: NativeSyntheticEvent<TextInputContentSizeChangeEventData>) => {
    const h = e.nativeEvent.contentSize.height;
    if (lastHeightRef.current > 0 && h > lastHeightRef.current + 4) {
      onGrowBlock(block.id);
    }
    lastHeightRef.current = h;
  };

  const placeholder = isOnlyEmpty && isFirstText
    ? t('Zapisz myśl…', 'Start writing…')
    : isHeading
      ? t('Nagłówek', 'Heading')
      : undefined;

  return (
    <View
      ref={node => registerRow(block.id, node)}
      onLayout={onRowLayout}
      style={[
        styles.row,
        {
          alignItems: 'flex-start',
          gap: isTask ? 8 : isBullet ? 6 : 0,
          marginTop: isHeading && index > 0 ? 12 : 1,
          marginBottom: isHeading ? 3 : 2,
          paddingVertical: 1,
          backgroundColor: highlighted ? c.tint : undefined,
          borderRadius: 8,
        },
      ]}>
      {isTask ? (
        <Pressable
          accessibilityRole="checkbox"
          accessibilityState={{ checked: done }}
          accessibilityLabel={t('Zadanie', 'Task')}
          onPress={() => onToggleTaskBlock(block.id)}
          hitSlop={8}
          style={{ paddingTop: 2, paddingRight: 1 }}>
          <Icon name={done ? 'checkmark-circle' : 'ellipse-outline'} color={done ? c.accent : c.dim} size={23} />
        </Pressable>
      ) : isBullet ? (
        <View style={{ width: 20, alignItems: 'center', paddingTop: 1 }}>
          <Txt muted style={{ fontSize: 18, lineHeight: 27, fontWeight: '700' }}>•</Txt>
        </View>
      ) : null}
      <TextInput
        key={syncGen}
        ref={node => registerInput(block.id, node)}
        multiline
        scrollEnabled={false}
        submitBehavior="submit"
        returnKeyType={Platform.OS === 'ios' ? 'default' : 'next'}
        selectionColor={c.accent}
        cursorColor={c.accent}
        placeholderTextColor={c.dim}
        underlineColorAndroid="transparent"
        placeholder={placeholder}
        style={[
          styles.grow,
          baseTextStyle,
          {
            padding: 0,
            paddingTop: 0,
            paddingBottom: 0,
            margin: 0,
            minHeight: isHeading ? 32 : 28,
            textAlignVertical: 'top',
          },
        ]}
        onFocus={() => onFocusBlock(block.id)}
        onSelectionChange={handleSelectionChange}
        onChangeText={text => onChangeTextBlock(block.id, text)}
        onSubmitEditing={() => onSubmitBlock(block.id)}
        onKeyPress={handleKeyPress}
        onContentSizeChange={handleContentSizeChange}>
        <Text style={baseTextStyle}>
          {spans.length === 0
            ? ''
            : spans.map(span =>
                span.type === 'date' ? (
                  <Text
                    key={`${span.runIndex}:${span.start}`}
                    style={{
                      backgroundColor: selectedDateStart === span.start ? c.button : c.tint,
                      color: selectedDateStart === span.start ? '#fff' : c.accent,
                      fontSize: isHeading ? 17 : 15,
                      fontWeight: '600',
                    }}>
                    {span.text}
                  </Text>
                ) : (
                  <Text
                    key={`${span.runIndex}:${span.start}`}
                    style={{
                      color: done ? c.dim : c.ink,
                      fontWeight: isHeading || span.marks?.bold ? '700' : '400',
                      fontStyle: span.marks?.italic ? 'italic' : 'normal',
                      textDecorationLine: done || span.marks?.strike ? 'line-through' : 'none',
                    }}>
                    {span.text}
                  </Text>
                ),
              )}
        </Text>
      </TextInput>
    </View>
  );
});

export function Editor({ remote, acknowledge, session, book, otherBytes, change, mutate, close, showStory }: {
  remote?: Note; acknowledge: (sent: Session, remote: Note) => void;
  session: Session; book: Book; otherBytes: number; change: (draft: Draft) => void; mutate: Mutate; close: (saved?: string) => void; showStory: ShowStory;
}) {
  const { t, c, language } = useUI();
  const { select } = useContext(Playback);
  const { draft, original } = session;

  const [blocks, setBlocks] = useState<RichBlock[]>(() => parseDocument(draft.body));
  const blocksRef = useRef<RichBlock[]>(blocks);
  blocksRef.current = blocks;
  const lastSerializedRef = useRef<string>(draft.body);

  // Re-sync local rich blocks only when draft.body changes externally (e.g. live remote sync).
  useEffect(() => {
    if (draft.body !== lastSerializedRef.current) {
      lastSerializedRef.current = draft.body;
      const parsed = parseDocument(draft.body, blocksRef.current);
      blocksRef.current = parsed;
      setBlocks(parsed);
    }
  }, [draft.body]);

  const [focusedBlockId, setFocusedBlockId] = useState<string | undefined>(undefined);
  const focusedBlockIdRef = useRef<string | undefined>(undefined);
  focusedBlockIdRef.current = focusedBlockId;

  const [activeSelection, setActiveSelection] = useState<Range>(caret(0));
  const selectionsRef = useRef(new Map<string, Range>());
  const [pendingMarks, setPendingMarks] = useState<Marks | undefined>(undefined);
  const pendingMarksRef = useRef<Marks | undefined>(undefined);
  pendingMarksRef.current = pendingMarks;

  const [syncGens, setSyncGens] = useState<Record<string, number>>({});
  const [keyboardVisible, setKeyboardVisible] = useState(false);

  const [tool, setTool] = useState<Tool>();
  const [finishPending, setFinishPending] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState(false);
  const [highlight, setHighlight] = useState(session.line);
  const jumped = useRef(false);
  const retryScroll = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const ensureTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const targetIndex = useRef<number | undefined>(undefined);
  const attempts = useRef(0);

  useEffect(() => () => {
    clearTimeout(retryScroll.current);
    clearTimeout(ensureTimer.current);
  }, []);

  const scroll = useRef<FlatList<RichBlock>>(null);
  const listContainerRef = useRef<View>(null);
  const scrollOffsetRef = useRef(0);
  const inputRefs = useRef(new Map<string, TextInput>());
  const rowRefs = useRef(new Map<string, View>());
  const pendingFocusRef = useRef<{ id: string; start: number; end: number } | null>(null);

  const mediaById = useMemo(() => new Map(draft.media.map(m => [m.id, m])), [draft.media]);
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
          acknowledge(sent, updated);
        } else setSaveError(true);
      })().finally(() => { writing.current = undefined; });
    }, 700);
    return () => clearInterval(timer);
  }, [live, dirty, saving, book.readOnly, saveError, mutate, acknowledge]);

  const patch = useCallback((fields: Partial<Draft>) => {
    if (book.readOnly || saving) return;
    setSaveError(false);
    change({ ...latest.current.draft, ...fields });
  }, [book.readOnly, saving, change]);

  const commitBlocks = useCallback((nextBlocks: RichBlock[], nextMedia?: Media[]) => {
    const safeBlocks: RichBlock[] = nextBlocks.length > 0
      ? nextBlocks
      : [{ id: newBlockId(), type: 'text', kind: 'paragraph', runs: [] }];
    const serialized = serializeDocument(safeBlocks);
    lastSerializedRef.current = serialized;
    blocksRef.current = safeBlocks;
    setBlocks(safeBlocks);
    patch(nextMedia !== undefined ? { body: serialized, media: nextMedia } : { body: serialized });
  }, [patch]);

  const ensureBlockVisible = useCallback((blockId?: string, delay = 0) => {
    const id = blockId ?? focusedBlockIdRef.current;
    if (!id) return;
    clearTimeout(ensureTimer.current);
    const run = () => {
      const row = rowRefs.current.get(id);
      const container = listContainerRef.current;
      if (!row || !container) return;
      container.measureInWindow((_cx, cy, _cw, ch) => {
        if (ch <= 0) return;
        row.measureInWindow((_rx, ry, _rw, rh) => {
          const listTop = cy + 8;
          const listBottom = cy + ch - 32;
          const rowBottom = ry + rh;
          if (rowBottom > listBottom) {
            const delta = rowBottom - listBottom;
            scroll.current?.scrollToOffset({
              offset: Math.max(0, scrollOffsetRef.current + delta),
              animated: true,
            });
          } else if (ry < listTop) {
            const delta = listTop - ry;
            scroll.current?.scrollToOffset({
              offset: Math.max(0, scrollOffsetRef.current - delta),
              animated: true,
            });
          }
        });
      });
    };
    if (delay > 0) {
      ensureTimer.current = setTimeout(run, delay);
    } else {
      requestAnimationFrame(run);
    }
  }, []);

  const focusBlock = useCallback((id: string, start: number, end = start) => {
    selectionsRef.current.set(id, { start, end });
    setFocusedBlockId(id);
    setActiveSelection({ start, end });
    setPendingMarks(undefined);
    const node = inputRefs.current.get(id);
    if (node) {
      pendingFocusRef.current = null;
      node.focus();
      requestAnimationFrame(() => {
        inputRefs.current.get(id)?.setSelection(start, end);
        ensureBlockVisible(id, 40);
      });
    } else {
      pendingFocusRef.current = { id, start, end };
    }
  }, [ensureBlockVisible]);

  const registerInput = useCallback((id: string, node: TextInput | null) => {
    if (node) {
      inputRefs.current.set(id, node);
      if (pendingFocusRef.current?.id === id) {
        const { start, end } = pendingFocusRef.current;
        pendingFocusRef.current = null;
        node.focus();
        requestAnimationFrame(() => {
          inputRefs.current.get(id)?.setSelection(start, end);
          ensureBlockVisible(id, 40);
        });
      }
    } else {
      inputRefs.current.delete(id);
    }
  }, [ensureBlockVisible]);

  const registerRow = useCallback((id: string, node: View | null) => {
    if (node) rowRefs.current.set(id, node);
    else rowRefs.current.delete(id);
  }, []);

  const bumpSyncGen = useCallback((id: string) => {
    setSyncGens(prev => ({ ...prev, [id]: (prev[id] ?? 0) + 1 }));
  }, []);

  const targetLine = Math.max(0, Math.min(blocks.length - 1, (highlight ?? 0) - 1));
  const seekLine = useCallback((index: number) => {
    targetIndex.current = index;
    scroll.current?.scrollToIndex({ index, animated: false, viewPosition: 0.25 });
  }, []);

  const jumpToHit = useCallback(() => {
    if (!highlight || jumped.current) return;
    seekLine(targetLine);
  }, [highlight, seekLine, targetLine]);

  const stopSeeking = useCallback(() => {
    targetIndex.current = undefined;
    clearTimeout(retryScroll.current);
    attempts.current = 0;
  }, []);

  const endEdit = useCallback(() => {
    Keyboard.dismiss();
    setFocusedBlockId(undefined);
    setPendingMarks(undefined);
  }, []);

  const handleKeyboardChange = useCallback((visible: boolean) => {
    setKeyboardVisible(visible);
    if (visible && focusedBlockIdRef.current) {
      // Wait briefly for keyboard spacer + layout to settle, then scroll active line cleanly into view.
      ensureBlockVisible(focusedBlockIdRef.current, Platform.OS === 'ios' ? 280 : 120);
    }
  }, [ensureBlockVisible]);

  const onFocusBlock = useCallback((id: string) => {
    setHighlight(undefined);
    setFocusedBlockId(id);
    setPendingMarks(undefined);
    const saved = selectionsRef.current.get(id);
    if (saved) setActiveSelection(saved);
    ensureBlockVisible(id, Platform.OS === 'ios' ? 120 : 80);
  }, [ensureBlockVisible]);

  const onSelectionChangeBlock = useCallback((id: string, sel: Range) => {
    const prev = selectionsRef.current.get(id);
    selectionsRef.current.set(id, sel);
    if (focusedBlockIdRef.current === id) {
      setActiveSelection(sel);
      if (!prev || prev.start !== sel.start || prev.end !== sel.end) {
        setPendingMarks(undefined);
      }
    }
  }, []);

  const onChangeTextBlock = useCallback((id: string, nextText: string) => {
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === id);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;

    const hint = selectionsRef.current.get(id);
    const prevVisible = projectBlock(block.runs, language).text;

    if (nextText.includes('\n') || nextText.includes('\r')) {
      const res = applyMultilineChange(block, nextText, language, hint, pendingMarksRef.current);
      const nextBlocks = [...currentBlocks];
      nextBlocks.splice(index, 1, ...res.blocks);
      commitBlocks(nextBlocks);
      const firstAfter = res.blocks[0];
      if (firstAfter.type === 'text') {
        const afterVisible = projectBlock(firstAfter.runs, language).text;
        if (afterVisible === prevVisible) {
          if (afterVisible === '') inputRefs.current.get(id)?.clear();
          else bumpSyncGen(id);
        }
      }
      const focusTarget = res.blocks[res.focusIndex];
      if (focusTarget?.type === 'text') {
        focusBlock(focusTarget.id, res.caretOffset);
      }
      return;
    }

    const res = applyVisibleEdit(block, nextText, language, hint, pendingMarksRef.current);
    const nextBlocks = [...currentBlocks];
    nextBlocks[index] = res.block;
    commitBlocks(nextBlocks);

    if (res.clearPending) {
      setPendingMarks(undefined);
    }

    const afterVisible = projectBlock(res.block.runs, language).text;
    selectionsRef.current.set(id, caret(res.caretOffset));
    if (focusedBlockIdRef.current === id) {
      setActiveSelection(caret(res.caretOffset));
    }
    if (res.transformed) {
      if (afterVisible === prevVisible && afterVisible === '') {
        inputRefs.current.get(id)?.clear();
      } else if (afterVisible === prevVisible) {
        bumpSyncGen(id);
      }
      requestAnimationFrame(() => {
        inputRefs.current.get(id)?.setSelection(res.caretOffset, res.caretOffset);
      });
    }
  }, [language, commitBlocks, focusBlock, bumpSyncGen]);

  const onSubmitBlock = useCallback((id: string) => {
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === id);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;

    const visibleLen = projectBlock(block.runs, language).text.length;
    const sel = selectionsRef.current.get(id) ?? caret(visibleLen);
    const start = Math.min(sel.start, sel.end);
    const end = Math.max(sel.start, sel.end);

    let working = block;
    if (start < end) {
      const prevText = projectBlock(block.runs, language).text;
      working = applyVisibleEdit(block, prevText.slice(0, start) + prevText.slice(end), language, sel).block;
    }

    const res = splitBlockOnEnter(working, start, language);
    const nextBlocks = [...currentBlocks];
    nextBlocks.splice(index, 1, ...res.blocks);
    commitBlocks(nextBlocks);

    const targetBlock = res.blocks[res.focusIndex];
    if (targetBlock) {
      focusBlock(targetBlock.id, res.caretOffset);
      ensureBlockVisible(targetBlock.id, 60);
    }
  }, [language, commitBlocks, focusBlock, ensureBlockVisible]);

  const onBackspaceBlock = useCallback((id: string) => {
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === id);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;

    const sel = selectionsRef.current.get(id) ?? caret(0);
    if (sel.start !== 0 || sel.end !== 0) return;

    // First Backspace at offset 0 of a styled block resets it to plain paragraph (Apple Notes feel).
    if (block.kind !== 'paragraph') {
      const nextBlocks = [...currentBlocks];
      nextBlocks[index] = { ...block, kind: 'paragraph', checked: undefined };
      commitBlocks(nextBlocks);
      return;
    }

    if (index === 0) return;
    const prev = currentBlocks[index - 1];
    if (prev.type === 'text') {
      const joinOffset = projectBlock(prev.runs, language).text.length;
      const merged: TextBlock = {
        ...prev,
        runs: normalizeRuns([...prev.runs, ...block.runs]),
      };
      const nextBlocks = [...currentBlocks];
      nextBlocks.splice(index - 1, 2, merged);
      commitBlocks(nextBlocks);
      focusBlock(prev.id, joinOffset);
    }
  }, [language, commitBlocks, focusBlock]);

  const onToggleTaskBlock = useCallback((id: string) => {
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === id);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text' || block.kind !== 'task') return;
    const nextBlocks = [...currentBlocks];
    nextBlocks[index] = { ...block, checked: !block.checked };
    commitBlocks(nextBlocks);
  }, [commitBlocks]);

  const onGrowBlock = useCallback((id: string) => {
    if (focusedBlockIdRef.current === id) {
      ensureBlockVisible(id, 30);
    }
  }, [ensureBlockVisible]);

  const getActiveTarget = useCallback((): BlockTarget => {
    const currentBlocks = blocksRef.current;
    if (focusedBlockIdRef.current) {
      const found = currentBlocks.find(b => b.id === focusedBlockIdRef.current);
      if (found?.type === 'text') {
        const len = projectBlock(found.runs, language).text.length;
        const sel = selectionsRef.current.get(found.id) ?? caret(len);
        return { blockId: found.id, selection: sel };
      }
    }
    for (let i = currentBlocks.length - 1; i >= 0; i--) {
      const b = currentBlocks[i];
      if (b.type === 'text') {
        const len = projectBlock(b.runs, language).text.length;
        return { blockId: b.id, selection: caret(len) };
      }
    }
    const created: TextBlock = { id: newBlockId(), type: 'text', kind: 'paragraph', runs: [] };
    commitBlocks([...currentBlocks, created]);
    return { blockId: created.id, selection: caret(0) };
  }, [language, commitBlocks]);

  const activeBlock = useMemo(() => {
    const id = focusedBlockId;
    if (!id) return undefined;
    const found = blocks.find(b => b.id === id);
    return found?.type === 'text' ? found : undefined;
  }, [blocks, focusedBlockId]);

  const activeMarks = useMemo(() => {
    if (!activeBlock) return {};
    return marksAtSelection(activeBlock.runs, activeSelection, language, pendingMarks);
  }, [activeBlock, activeSelection, language, pendingMarks]);

  const activeDateSpan = useMemo(() => {
    if (!activeBlock) return undefined;
    return dateAtSelection(activeBlock.runs, activeSelection, language);
  }, [activeBlock, activeSelection, language]);

  const applyInlineMark = useCallback((mark: Mark) => {
    const target = getActiveTarget();
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === target.blockId);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;

    const { start, end } = target.selection;
    if (start === end) {
      const base = marksAtSelection(block.runs, target.selection, language, pendingMarksRef.current);
      const next = cleanMarks({ ...base, [mark]: !base[mark] });
      setPendingMarks(next);
      if (focusedBlockIdRef.current !== block.id) {
        focusBlock(block.id, start);
        setPendingMarks(next);
      }
      return;
    }

    const updated = toggleInlineMark(block, target.selection, mark, language);
    const nextBlocks = [...currentBlocks];
    nextBlocks[index] = updated;
    commitBlocks(nextBlocks);
    requestAnimationFrame(() => {
      inputRefs.current.get(block.id)?.focus();
      inputRefs.current.get(block.id)?.setSelection(start, end);
    });
  }, [getActiveTarget, language, commitBlocks, focusBlock]);

  const applyBlockStyle = useCallback((kind: 'heading' | 'bullet' | 'task') => {
    const target = getActiveTarget();
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === target.blockId);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;

    const updated = toggleBlockKind(block, kind);
    const nextBlocks = [...currentBlocks];
    nextBlocks[index] = updated;
    commitBlocks(nextBlocks);
    if (focusedBlockIdRef.current !== block.id) {
      focusBlock(block.id, target.selection.start, target.selection.end);
    } else {
      ensureBlockVisible(block.id, 60);
    }
  }, [getActiveTarget, commitBlocks, focusBlock, ensureBlockVisible]);

  const openTool = useCallback((next: Tool) => {
    select();
    endEdit();
    setTool(next);
  }, [select, endEdit]);

  const closeTool = useCallback(() => {
    select();
    setTool(undefined);
  }, [select]);

  const chooseDate = useCallback(() => {
    const target = getActiveTarget();
    const block = blocksRef.current.find(b => b.id === target.blockId);
    const dateSpan = block?.type === 'text' ? dateAtSelection(block.runs, target.selection, language) : undefined;
    openTool({
      type: 'date',
      target: dateSpan
        ? { blockId: target.blockId, selection: { start: dateSpan.start, end: dateSpan.end } }
        : target,
      tag: dateSpan?.tag,
    });
  }, [getActiveTarget, language, openTool]);

  const applyDate = useCallback((tag?: Tag) => {
    if (tool?.type !== 'date') return;
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === tool.target.blockId);
    if (index !== -1) {
      const block = currentBlocks[index];
      if (block.type === 'text') {
        const res = applyDateToBlock(block, tool.target.selection, tag, language);
        const nextBlocks = [...currentBlocks];
        nextBlocks[index] = res.block;
        commitBlocks(nextBlocks);
      }
    }
    closeTool();
  }, [tool, language, commitBlocks, closeTool]);

  const insertMediaBlock = useCallback((media: Media, target: BlockTarget) => {
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === target.blockId);
    const insertAt = index === -1 ? currentBlocks.length : index + 1;
    const mediaBlock: MediaDocBlock = { id: newBlockId(), type: 'media', mediaId: media.id };
    const nextBlocks = [...currentBlocks];
    nextBlocks.splice(insertAt, 0, mediaBlock);
    if (!nextBlocks[insertAt + 1] || nextBlocks[insertAt + 1].type !== 'text') {
      nextBlocks.splice(insertAt + 1, 0, { id: newBlockId(), type: 'text', kind: 'paragraph', runs: [] });
    }
    commitBlocks(nextBlocks, [...latest.current.draft.media, media]);
  }, [commitBlocks]);

  const addMedia = useCallback((media: Media) => {
    if (tool?.type !== 'album') return;
    if (tool.album) {
      patch({ media: latest.current.draft.media.map(item => item.id === media.id ? media : item) });
    } else {
      insertMediaBlock(media, tool.target);
    }
    closeTool();
  }, [tool, patch, insertMediaBlock, closeTool]);

  const handleVoiceReady = useCallback((media: Media) => {
    insertMediaBlock(media, getActiveTarget());
  }, [insertMediaBlock, getActiveTarget]);

  const handleDictationReady = useCallback((text: string) => {
    const target = getActiveTarget();
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === target.blockId);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;
    const res = insertRichTextAt(block, target.selection, text, language);
    const nextBlocks = [...currentBlocks];
    nextBlocks[index] = res.block;
    commitBlocks(nextBlocks);
    bumpSyncGen(block.id);
    focusBlock(block.id, res.caretOffset);
  }, [getActiveTarget, language, commitBlocks, bumpSyncGen, focusBlock]);

  const handleConvertAudioToText = useCallback((media: Media) => {
    if (!media.transcript?.trim()) return;
    const converted: Media = {
      id: media.id,
      kind: 'transcript',
      title: media.title,
      transcript: media.transcript,
      durationSecs: media.durationSecs,
      recordedAt: media.recordedAt,
      files: [],
    };
    patch({ media: latest.current.draft.media.map(m => m.id === media.id ? converted : m) });
  }, [patch]);

  const handleSetAudioPolicy = useCallback((media: Media, policy: AudioPolicy | null) => {
    const updated: Media = {
      ...media,
      audioPolicy: policy ?? undefined,
    };
    patch({ media: latest.current.draft.media.map(m => m.id === media.id ? updated : m) });
  }, [patch]);

  const voiceCapture = useVoiceCapture({
    disabled: readOnly,
    limit: available,
    onVoiceReady: handleVoiceReady,
    onDictationReady: handleDictationReady,
    onActiveChange: active => { if (active) select(); },
  });

  const handleEditAlbum = useCallback((m: Media) => {
    openTool({ type: 'album', album: m, target: getActiveTarget() });
  }, [openTool, getActiveTarget]);

  const attachPdf = useCallback(async () => {
    const target = getActiveTarget();
    try {
      const picked = await DocumentPicker.getDocumentAsync({
        type: 'application/pdf',
        copyToCacheDirectory: true,
      });
      if (picked.canceled || !picked.assets.length) return;
      const asset = picked.assets[0];
      const data = await readPdf(asset.uri, available);
      let pages = 1;
      let text: string | undefined;
      try {
        const extracted = await execute({ op: 'extractPdf', data });
        if (typeof extracted?.pages === 'number' && extracted.pages > 0) pages = extracted.pages;
        if (typeof extracted?.text === 'string' && extracted.text.trim()) text = extracted.text;
      } catch {
        // Fallback if text extraction fails on scanned PDF
      }
      let preview: string | undefined;
      try {
        const cover = await renderPdfPage(data, 0, 180);
        if (cover.pageCount > 0) pages = Math.max(pages, cover.pageCount);
        if (cover.data && cover.data.length <= 32768) preview = cover.data;
      } catch {
        // Cover thumbnail is optional
      }
      const title = (asset.name || t('Dokument PDF', 'PDF document')).replace(/\.pdf$/i, '').slice(0, 120);
      const pdfMedia: Media = {
        id: randomUUID(),
        kind: 'pdf',
        title: title || t('Dokument PDF', 'PDF document'),
        pages,
        ...(text ? { text } : {}),
        files: [{ mime: 'application/pdf', data, ...(preview ? { preview } : {}) }],
      };
      const currentBlocks = blocksRef.current;
      const index = currentBlocks.findIndex(b => b.id === target.blockId);
      const insertAt = index === -1 ? currentBlocks.length : index + 1;
      const mediaBlock: MediaDocBlock = { id: newBlockId(), type: 'media', mediaId: pdfMedia.id };
      const nextBlocks = [...currentBlocks];
      nextBlocks.splice(insertAt, 0, mediaBlock);
      if (!nextBlocks[insertAt + 1] || nextBlocks[insertAt + 1].type !== 'text') {
        nextBlocks.splice(insertAt + 1, 0, { id: newBlockId(), type: 'text', kind: 'paragraph', runs: [] });
      }
      commitBlocks(nextBlocks, [...latest.current.draft.media, pdfMedia]);
    } catch {
      Alert.alert(
        'PDF',
        t(
          'Nie udało się dodać pliku PDF. Sprawdź format i limit 24 MiB na notatnik.',
          'Could not attach PDF. Check format and the 24 MiB notebook limit.',
        ),
      );
    }
  }, [getActiveTarget, available, commitBlocks, t]);

  const removeMedia = useCallback((media: Media) => {
    Alert.alert(t('Usunąć załącznik?', 'Delete attachment?'), media.title, [
      { text: t('Anuluj', 'Cancel'), style: 'cancel' },
      {
        text: t('Usuń', 'Delete'),
        style: 'destructive',
        onPress: () => {
          endEdit();
          const nextBlocks = blocksRef.current.filter(
            b => !(b.type === 'media' && b.mediaId === media.id),
          );
          commitBlocks(nextBlocks, latest.current.draft.media.filter(m => m.id !== media.id));
        },
      },
    ]);
  }, [t, endEdit, commitBlocks]);

  const done = useCallback(async (asCopy = false) => {
    if (saving) return;
    if (writing.current) { await writing.current; setFinishPending(true); return; }
    endEdit();
    if (!dirty || book.readOnly) return close();
    setSaving(true);
    const currentDraft = latest.current.draft;
    const value = asCopy && original && !original.hidden
      ? { ...currentDraft, id: undefined, revision: undefined, title: `${currentDraft.title} · ${t('kopia', 'copy')}` }
      : currentDraft;
    const result = await mutate(saveCommand(value, asCopy ? undefined : original));
    if (result) close(result.createdId);
    else {
      setSaving(false);
      setSaveError(true);
    }
  }, [saving, endEdit, dirty, book.readOnly, close, original, t, mutate]);

  useEffect(() => {
    if (finishPending) { setFinishPending(false); void done(); }
  }, [finishPending, done]);

  useBack(() => {
    if (voiceCapture.active) voiceCapture.cancel();
    else if (tool) closeTool();
    else void done();
  });

  const discard = () => {
    Alert.alert(t('Odrzucić zmiany?', 'Discard changes?'), undefined, [
      { text: t('Wróć do edycji', 'Keep editing'), style: 'cancel' },
      { text: t('Odrzuć', 'Discard'), style: 'destructive', onPress: () => close() },
    ]);
  };

  const firstTextIndex = useMemo(() => blocks.findIndex(b => b.type === 'text'), [blocks]);
  const isOnlyEmpty = blocks.length === 1 && blocks[0].type === 'text' && blocks[0].runs.length === 0 && blocks[0].kind === 'paragraph';

  const highlightedDateOffset = useMemo(() => {
    if (!highlight || highlight <= 0 || session.column === undefined) return undefined;
    const rawLine = draft.body.split('\n')[highlight - 1];
    if (!rawLine) return undefined;
    return mapRawColumnToVisible(rawLine, session.column, language);
  }, [highlight, session.column, draft.body, language]);

  return (
    <Layer keyboard={!tool} onKeyboardChange={handleKeyboardChange}>
      <View style={[styles.row, { paddingHorizontal: 10, minHeight: 52, gap: 4 }]}>
        <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={() => done()} disabled={saving} />
        <Icon name={original?.hidden ? 'lock-closed' : 'book'} size={16} color={book.color} />
        <Txt muted numberOfLines={1} style={[styles.grow, styles.small]}>
          {book.name}{live && !book.readOnly ? t(' · Autozapis', ' · Autosave') : ''}
        </Txt>
        {dirty && !book.readOnly && (
          <Action label={t('Odrzuć zmiany', 'Discard changes')} icon="arrow-undo-outline" disabled={saving} onPress={discard} />
        )}
        <Button label={saving ? t('Zapisuję…', 'Saving…') : t('Gotowe', 'Done')} onPress={() => done()} disabled={saving} />
      </View>

      {saveError && original && !original.hidden && (
        <Button
          icon="copy-outline"
          disabled={saving}
          label={t('Zapisz zmiany jako nową notatkę', 'Save changes as a new note')}
          active
          onPress={() => done(true)}
        />
      )}

      <View ref={listContainerRef} style={styles.grow}>
        <FlatList
          ref={scroll}
          data={blocks}
          keyExtractor={item => item.id}
          initialNumToRender={16}
          maxToRenderPerBatch={10}
          windowSize={9}
          removeClippedSubviews={false}
          onScroll={e => { scrollOffsetRef.current = e.nativeEvent.contentOffset.y; }}
          scrollEventThrottle={16}
          onContentSizeChange={jumpToHit}
          onScrollBeginDrag={() => { jumped.current = true; stopSeeking(); }}
          onScrollToIndexFailed={({ index, averageItemLength }) => {
            clearTimeout(retryScroll.current);
            if (attempts.current++ >= 8) return;
            scroll.current?.scrollToOffset({ offset: Math.max(0, index * averageItemLength), animated: false });
            retryScroll.current = setTimeout(() => { if (targetIndex.current === index) seekLine(index); }, 90);
          }}
          keyboardShouldPersistTaps="handled"
          keyboardDismissMode="interactive"
          contentContainerStyle={{ paddingHorizontal: 22, paddingTop: 14, paddingBottom: 120 }}
          ListHeaderComponent={
            <View style={[styles.row, { marginBottom: 18, alignItems: 'flex-start', backgroundColor: highlight === 0 ? c.tint : undefined, borderRadius: 10 }]}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('Zmień emoji', 'Change emoji')}
                disabled={readOnly}
                style={[styles.center, { height: 46, minWidth: 36 }]}
                onPress={() => openTool({ type: 'emoji' })}>
                {draft.emoji ? <Txt style={{ fontSize: 32 }}>{draft.emoji}</Txt> : <Icon name="happy-outline" color={c.dim} size={30} />}
              </Pressable>
              <TextInput
                style={[styles.title, styles.grow, { color: c.ink, paddingVertical: 3 }]}
                placeholderTextColor={c.dim}
                selectionColor={c.accent}
                cursorColor={c.accent}
                value={draft.title}
                placeholder={t('Tytuł', 'Title')}
                autoFocus={!original}
                editable={!readOnly}
                multiline
                submitBehavior="submit"
                returnKeyType={Platform.OS === 'ios' ? 'default' : 'next'}
                onChangeText={title => patch({ title: title.replace(/\n/g, ' ') })}
                onFocus={() => { setFocusedBlockId(undefined); setHighlight(undefined); setPendingMarks(undefined); }}
                onSubmitEditing={() => {
                  stopSeeking();
                  const current = blocksRef.current;
                  const first = current.find(b => b.type === 'text');
                  if (first) {
                    const len = projectBlock(first.runs, language).text.length;
                    focusBlock(first.id, len);
                  } else {
                    const created: TextBlock = { id: newBlockId(), type: 'text', kind: 'paragraph', runs: [] };
                    commitBlocks([...current, created]);
                    focusBlock(created.id, 0);
                  }
                }}
              />
            </View>
          }
          renderItem={({ item, index }) => {
            const media = item.type === 'media' ? mediaById.get(item.mediaId) : undefined;
            const isHighlighted = highlight === index + 1;
            return (
              <BlockRow
                block={item}
                index={index}
                isFirstText={index === firstTextIndex}
                isOnlyEmpty={isOnlyEmpty}
                readOnly={readOnly}
                syncGen={syncGens[item.id] ?? 0}
                highlighted={isHighlighted}
                selectedDateStart={isHighlighted ? highlightedDateOffset : undefined}
                media={media}
                original={original}
                showStory={showStory}
                registerInput={registerInput}
                registerRow={registerRow}
                onFocusBlock={onFocusBlock}
                onSelectionChangeBlock={onSelectionChangeBlock}
                onChangeTextBlock={onChangeTextBlock}
                onSubmitBlock={onSubmitBlock}
                onBackspaceBlock={onBackspaceBlock}
                onToggleTaskBlock={readOnly ? () => { patch({ body: toggleTask(draft.body, index) }); } : onToggleTaskBlock}
                onGrowBlock={onGrowBlock}
                onRowLayout={highlight && targetLine === index && !jumped.current ? () => { jumpToHit(); jumped.current = true; } : undefined}
                onOpenDateReadOnly={undefined}
                onEditAlbum={handleEditAlbum}
                onRemoveMedia={removeMedia}
                onConvertAudioToText={handleConvertAudioToText}
                onSetAudioPolicy={handleSetAudioPolicy}
              />
            );
          }}
          ListFooterComponent={
            !readOnly ? (
              <Pressable
                style={{ minHeight: 160 }}
                accessibilityLabel={t('Dopisz tekst', 'Append text')}
                onPress={() => {
                  const current = blocksRef.current;
                  const last = current[current.length - 1];
                  if (last?.type === 'text') {
                    const len = projectBlock(last.runs, language).text.length;
                    focusBlock(last.id, len);
                  } else {
                    const created: TextBlock = { id: newBlockId(), type: 'text', kind: 'paragraph', runs: [] };
                    commitBlocks([...current, created]);
                    focusBlock(created.id, 0);
                  }
                }}
              />
            ) : null
          }
        />
      </View>

      {!book.readOnly && (
        <View
          pointerEvents={saving ? 'none' : 'auto'}
          style={{
            position: 'relative',
            borderTopColor: c.line,
            borderTopWidth: StyleSheet.hairlineWidth,
            backgroundColor: c.paper,
            overflow: 'visible',
          }}>
          <View
            style={[
              styles.row,
              {
                paddingHorizontal: 10,
                paddingVertical: 6,
                gap: 4,
              },
            ]}>
            <ScrollView
              horizontal
              keyboardShouldPersistTaps="always"
              showsHorizontalScrollIndicator={false}
              contentContainerStyle={[styles.row, { gap: 4, paddingRight: 6 }]}>
              {activeDateSpan?.tag && (
                <Button
                  icon="calendar"
                  active
                  label={formatDatePill(activeDateSpan.tag, language).trim()}
                  onPress={chooseDate}
                  style={{ minHeight: 38, borderRadius: 12 }}
                />
              )}
              <ToolbarToggle
                active={activeBlock?.kind === 'task'}
                icon={activeBlock?.kind === 'task' ? 'checkmark-circle' : 'checkmark-circle-outline'}
                label={t('Zadanie', 'Task')}
                onPress={() => applyBlockStyle('task')}
              />
              <ToolbarToggle
                active={activeBlock?.kind === 'bullet'}
                icon="list"
                label={t('Lista', 'Bullets')}
                onPress={() => applyBlockStyle('bullet')}
              />
              <ToolbarTextToggle
                active={activeBlock?.kind === 'heading'}
                label={t('Nagłówek', 'Heading')}
                text="Aa"
                textStyle={{ fontSize: 16, fontWeight: '700' }}
                onPress={() => applyBlockStyle('heading')}
              />
              <View style={{ width: StyleSheet.hairlineWidth, height: 22, backgroundColor: c.line, marginHorizontal: 2 }} />
              <ToolbarTextToggle
                active={!!activeMarks.bold}
                label={t('Pogrubienie', 'Bold')}
                text="B"
                textStyle={{ fontSize: 18, fontWeight: '700' }}
                onPress={() => applyInlineMark('bold')}
              />
              <ToolbarTextToggle
                active={!!activeMarks.italic}
                label={t('Kursywa', 'Italic')}
                text="I"
                textStyle={{ fontSize: 18, fontStyle: 'italic', fontWeight: '500' }}
                onPress={() => applyInlineMark('italic')}
              />
              <ToolbarTextToggle
                active={!!activeMarks.strike}
                label={t('Przekreślenie', 'Strike')}
                text="S"
                textStyle={{ fontSize: 18, textDecorationLine: 'line-through' }}
                onPress={() => applyInlineMark('strike')}
              />
              <View style={{ width: StyleSheet.hairlineWidth, height: 22, backgroundColor: c.line, marginHorizontal: 2 }} />
              <ToolbarToggle
                active={!!activeDateSpan}
                icon="calendar-outline"
                label={t('Data', 'Date')}
                onPress={chooseDate}
              />
              <ToolbarToggle
                active={false}
                icon="images-outline"
                label={t('Album', 'Album')}
                onPress={() => openTool({ type: 'album', target: getActiveTarget() })}
              />
            </ScrollView>
            {/* Pinned right action area: Mic is outside ScrollView so left/right/up gestures never conflict! */}
            <View style={{ width: StyleSheet.hairlineWidth, height: 22, backgroundColor: c.line }} />
            {voiceCapture.trigger}
            <ToolbarToggle
              active={false}
              icon="document-text-outline"
              label="PDF"
              onPress={() => void attachPdf()}
            />
            {keyboardVisible && (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('Ukryj klawiaturę', 'Dismiss keyboard')}
                onPress={endEdit}
                style={({ pressed }) => [
                  styles.center,
                  {
                    width: 38,
                    height: 38,
                    borderRadius: 12,
                    backgroundColor: c.wash,
                    opacity: pressed ? 0.6 : 1,
                  },
                ]}>
                <Icon name="chevron-down" size={20} color={c.ink} />
              </Pressable>
            )}
          </View>
          {voiceCapture.overlay}
        </View>
      )}

      {book.readOnly && <Txt muted style={{ textAlign: 'center', padding: 12 }}>{t('Tylko odczyt', 'Read only')}</Txt>}
      {tool?.type === 'date' && <DateSheet value={tool.tag} apply={applyDate} close={closeTool} />}
      {tool?.type === 'album' && (
        <AlbumSheet
          album={tool.album}
          close={closeTool}
          apply={addMedia}
          limit={available + (tool.album ? mediaBytes([tool.album]) : 0)}
        />
      )}
      {tool?.type === 'emoji' && (
        <Sheet title={t('Symbol notatki', 'Note symbol')} close={closeTool}>
          <View style={{ flexDirection: 'row', flexWrap: 'wrap' }}>
            {emojis.map(emoji => (
              <Pressable
                key={emoji}
                onPress={() => { patch({ emoji }); closeTool(); }}
                style={[styles.center, { width: '16.66%', height: 52 }]}>
                <Txt style={{ fontSize: 30 }}>{emoji}</Txt>
              </Pressable>
            ))}
          </View>
          <Field value={draft.emoji} placeholder={t('Własne emoji', 'Custom emoji')} onChangeText={emoji => patch({ emoji })} maxLength={16} />
          <Button label={t('Gotowe', 'Done')} onPress={closeTool} />
        </Sheet>
      )}
    </Layer>
  );
}

function ToolbarToggle({
  icon,
  label,
  active,
  onPress,
}: {
  icon: Parameters<typeof Icon>[0]['name'];
  label: string;
  active: boolean;
  onPress: () => void;
}) {
  const { c } = useUI();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ selected: active }}
      onPress={onPress}
      style={({ pressed }) => [
        styles.center,
        {
          width: 40,
          height: 38,
          borderRadius: 11,
          backgroundColor: active ? c.tint : 'transparent',
          opacity: pressed ? 0.55 : 1,
        },
      ]}>
      <Icon name={icon} color={active ? c.accent : c.ink} size={21} />
    </Pressable>
  );
}

function ToolbarTextToggle({
  text,
  label,
  active,
  textStyle,
  onPress,
}: {
  text: string;
  label: string;
  active: boolean;
  textStyle: TextStyle;
  onPress: () => void;
}) {
  const { c } = useUI();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ selected: active }}
      onPress={onPress}
      style={({ pressed }) => [
        styles.center,
        {
          minWidth: 38,
          height: 38,
          paddingHorizontal: 6,
          borderRadius: 11,
          backgroundColor: active ? c.tint : 'transparent',
          opacity: pressed ? 0.55 : 1,
        },
      ]}>
      <Txt style={[textStyle, { color: active ? c.accent : c.ink }]}>{text}</Txt>
    </Pressable>
  );
}
