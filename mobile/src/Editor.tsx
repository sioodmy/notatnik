import MaterialCommunityIcons from '@expo/vector-icons/MaterialCommunityIcons';
import { Canvas, editableScene } from './Canvas';
import { Kanban } from './Kanban';
import { canvasIds, readBoard, type Board } from './kanbanData';
import { draftSearchId, linkLabel, positionLink, resolvePosition, type NoteLink, type WebLink } from './noteLinks';
import { SocialPreview } from './SocialPreview';
import { socialPreviewSource } from './socialPreviews';
import { Search, lineLabel } from './Search';
import { headingChoices, resolveHeading } from './headingChoices';
import { randomUUID } from 'expo-crypto';
import * as DocumentPicker from 'expo-document-picker';
import { memo, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  FlatList,
  Keyboard,
  Linking,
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
import { useKeyboardState } from 'react-native-keyboard-controller';
import { Playback } from './Audio';
import { DateSheet } from './Calendar';
import { dateDismissalsAt, hideIgnoredDates, useDateSuggestions, type DateSuggestion, type IgnoredDateSuggestions } from './dateSuggestions';
import type { Tag } from './dates';
import { readPdf } from './files';
import { AlbumSheet, MediaBlock, type ShowStory } from './Media';
import { maxBytes, mediaBytes, saveCommand, type AudioPolicy, type Book, type Draft, type Media, type Mutate, type Note } from './model';
import { execute, renderPdfPage } from './native';
import { Paragraph } from './NoteView';
import { InlineVariable, VariableHistory, variableProblem } from './VariableView';
import { VariablePicker } from './VariablePicker';
import { completionAt, mayContainVariableSyntax, projectVariables, spaceVariableInsertion, valueLabel, type VariableBook, type VariableChange, type VariableChip } from './variables';
import {
  applyDateToBlock,
  applyNoteLink,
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
  withoutLinkLabels,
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
import { extractTimesSkipping, splitTextByTimeMatches } from './timeNlp';
import { Action, Button, Field, Icon, Layer, Sheet, Txt, pageInset, styles, noteTypeface, typeface, useBack, useUI, type IconName } from './ui';
import { useVoiceCapture } from './VoiceCapture';
import { requestNoteTranscription } from './whisperRuntime';

export type Session = {
  draft: Draft;
  original?: Note;
  line?: number;
  column?: number;
  variableColumn?: number;
};

type BlockTarget = { blockId: string; selection: Range };
type BlockDateSuggestions = { block: TextBlock; text: string; matches: DateSuggestion[] };
type Tool =
  | { type: 'date'; target: BlockTarget; tag?: Tag }
  | { type: 'album'; album?: Media; target: BlockTarget }
  | { type: 'canvas'; target?: BlockTarget; card?: string; media?: Media; scene: NonNullable<ReturnType<typeof editableScene>> }
  | { type: 'emoji' }
  | { type: 'variable'; names: string[] }
  | { type: 'variablePicker'; target?: BlockTarget; resumeEditing: boolean };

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
  ignoredDates?: IgnoredDateSuggestions;
  focused: boolean;
  variables?: VariableChip[];
  variableRawLine?: string;
  selectedVariable?: number;
  onVariable: (names: string[]) => void;
  onLink: (link: NoteLink) => void;
  onToggleLinkPreview: (id: string, run: number, link: WebLink) => void;
  isLinkCompact: (id: string, run: number, link: WebLink) => boolean;
  onEditBlock: (id: string, offset: number) => void;
  onFocusedDates: (suggestions: BlockDateSuggestions) => void;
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
  onBoard: (media: Media) => void;
  onCanvas: (media: Media) => void;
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
  ignoredDates,
  focused,
  variables,
  variableRawLine,
  selectedVariable,
  onVariable,
  onLink,
  onToggleLinkPreview,
  isLinkCompact,
  onEditBlock,
  onFocusedDates,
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
  onBoard,
  onCanvas,
  onRemoveMedia,
  onConvertAudioToText,
  onSetAudioPolicy,
}: BlockRowProps) {
  const { c, t, language } = useUI();
  const lastHeightRef = useRef(0);
  const projection = useMemo(() => block.type === 'text' ? projectBlock(block.runs, language) : undefined, [block, language]);
  const detectedDates = useDateSuggestions(readOnly ? undefined : projection);
  const variableRanges = useMemo(() => projection
    ? projectVariables(withoutLinkLabels(projection), variables, variableRawLine ?? serializeBlock(block))
    : [], [projection, variables, variableRawLine, block]);
  const suggestions = useMemo(() => detectedDates.filter(range =>
    !variableRanges.some(v => v.start < range.end && v.end > range.start)), [detectedDates, variableRanges]);
  useEffect(() => {
    if (focused && !readOnly && block.type === 'text' && projection) {
      onFocusedDates({ block, text: projection.text, matches: suggestions });
    }
  }, [block, focused, onFocusedDates, projection, readOnly, suggestions]);

  if (block.type === 'media') {
    if (!media) return null;
    return (
      <View
        ref={node => registerRow(block.id, node)}
        onLayout={onRowLayout}
        style={{ marginVertical: 9, backgroundColor: highlighted ? c.tint : undefined, borderRadius: 14 }}>
        <MediaBlock
          block={media}
          showStory={media.kind === 'sheet' ? () => onCanvas(media) : showStory}
          onBoard={() => onBoard(media)}
          note={original}
          writable={!readOnly}
          onConvertAudioToText={!readOnly && onConvertAudioToText ? () => onConvertAudioToText(media) : undefined}
          onSetAudioPolicy={!readOnly && onSetAudioPolicy ? policy => onSetAudioPolicy(media, policy) : undefined}
        />
        {!readOnly && media.kind !== 'sheet' && media.kind !== 'kanban' && (
          <View style={[styles.row, { justifyContent: 'flex-end', marginTop: 4 }]}>
            {media.kind === 'album' && onEditAlbum && <Action icon="pencil-outline"
              label={t('Edytuj album', 'Edit album')} onPress={() => onEditAlbum(media)} color={c.dim} size={19} />}
            {onRemoveMedia && (
              <Action icon="trash-outline" label={t('Usuń załącznik', 'Remove attachment')} onPress={() => onRemoveMedia(media)} color={c.dim} />
            )}
          </View>
        )}
      </View>
    );
  }

  if (readOnly || (!focused && (variables?.length || block.runs.some(run => run.type === 'link')))) {
    return (
      <View
        ref={node => registerRow(block.id, node)}
        onLayout={onRowLayout}
        style={{ backgroundColor: highlighted ? c.tint : undefined, borderRadius: 6, marginVertical: 2 }}>
        <Paragraph
          line={serializeBlock(block)}
          variables={variables}
          variableRawLine={variableRawLine}
          selectedVariable={selectedVariable}
          onVariable={onVariable}
          onLink={onLink}
          onExpandLink={(run, link) => onToggleLinkPreview(block.id, run, link)}
          isLinkCompact={(run, link) => isLinkCompact(block.id, run, link)}
          press={!readOnly ? () => onEditBlock(block.id, projection!.text.length) : undefined}
          toggle={!readOnly ? () => onToggleTaskBlock(block.id) : undefined}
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
  const { text: projectedText, spans } = projection!;
  const dateRanges = spans.filter(s => s.type === 'date').map(s => ({ start: s.start, end: s.end }));
  const timeBg = `${c.accent}2e`;
  const visibleDates = hideIgnoredDates(suggestions, projectedText, ignoredDates);
  const timeMatches = dateRanges.length
    ? extractTimesSkipping(withoutLinkLabels(projection!), [...dateRanges, ...suggestions].sort((a, b) => a.start - b.start))
    : [];
  // Live variable results can update independently of the native input's text and selection.
  const highlights = [
    ...visibleDates.map(range => ({ ...range, underlineColor: c.accent })),
    ...timeMatches.filter(range => !variableRanges.some(v => v.start < range.end && v.end > range.start)).map(range => ({ ...range, backgroundColor: timeBg })),
  ].sort((a, b) => a.start - b.start);

  const baseTextStyle: TextStyle = {
    color: done ? c.dim : isHeading ? c.ink : c.copy,
    fontSize: isHeading ? 21 : 17,
    lineHeight: isHeading ? 29 : 27,
    ...noteTypeface(isHeading ? '700' : '400'),
    letterSpacing: isHeading ? -0.65 : -0.25,
    includeFontPadding: false,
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
          style={[styles.center, { marginTop: 4, width: 20, height: 20, borderRadius: 10, borderWidth: 1.5, borderColor: done ? c.accent : `${c.dim}88`, backgroundColor: done ? c.accent : undefined }]}>
          {done && <Icon name="checkmark" size={14} color={c.paper} />}
        </Pressable>
      ) : isBullet ? (
        <View style={{ width: 18, alignItems: 'center' }}>
          <Txt muted style={{ fontSize: 13, lineHeight: 27 }}>•</Txt>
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
                span.type !== 'text' ? (
                  <Text
                    key={`${span.runIndex}:${span.start}`}
                    style={{
                      backgroundColor: selectedDateStart === span.start ? c.button : c.tint,
                      color: selectedDateStart === span.start ? c.onButton : c.accent,
                      fontSize: isHeading ? 17 : 15,
                      ...noteTypeface('600'),
                    }}>
                    {span.text}
                  </Text>
                ) : (() => {
                  const textStyle: TextStyle = {
                    color: done ? c.dim : isHeading || span.marks?.bold ? c.ink : c.copy,
                    ...noteTypeface(isHeading || span.marks?.bold ? '700' : '400', !!span.marks?.italic),
                    textDecorationLine: done || span.marks?.strike ? 'line-through' : 'none',
                  };
                  const segments = splitTextByTimeMatches(span.text, span.start, highlights);
                  if (segments.length === 1 && !segments[0].highlighted) {
                    return (
                      <Text key={`${span.runIndex}:${span.start}`} style={textStyle}>
                        {span.text}
                      </Text>
                    );
                  }
                  return (
                    <Text key={`${span.runIndex}:${span.start}`} style={textStyle}>
                      {segments.map(seg =>
                        seg.highlighted ? (
                          <Text key={seg.key} style={{
                            backgroundColor: seg.backgroundColor,
                            textDecorationLine: seg.underlineColor ? (done ? 'underline line-through' : 'underline') : undefined,
                            textDecorationColor: seg.underlineColor,
                          }}>
                            {seg.text}
                          </Text>
                        ) : (
                          seg.text
                        ),
                      )}
                    </Text>
                  );
                })(),
              )}
        </Text>
      </TextInput>
    </View>
  );
});

export function Editor({ remote, acknowledge, session, book, notes, otherBytes, change, mutate, close, showStory, savedVariables }: {
  remote?: Note; acknowledge: (sent: Session, remote: Note) => void;
  session: Session; book: Book; notes: Note[]; otherBytes: number; change: (draft: Draft) => void; mutate: Mutate; close: (saved?: string, target?: VariableChange | { noteId: string; line: number }) => void; showStory: ShowStory; savedVariables?: VariableBook;
}) {
  const { t, c, language } = useUI();
  const { select } = useContext(Playback);
  const { draft, original } = session;

  const [blocks, setBlocks] = useState<RichBlock[]>(() => parseDocument(draft.body));
  const [previewOverrides, setPreviewOverrides] = useState<Record<string, boolean>>({});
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
  const [focusedDates, setFocusedDates] = useState<BlockDateSuggestions>();
  const [ignoredDates, setIgnoredDates] = useState<Record<string, IgnoredDateSuggestions>>({});
  useEffect(() => {
    setIgnoredDates(previous => {
      let changed = false;
      const next: typeof previous = {};
      for (const [id, ignored] of Object.entries(previous)) {
        const block = blocks.find(block => block.id === id);
        const text = block?.type === 'text' ? projectBlock(block.runs, language).text : undefined;
        if (text === ignored.text) {
          next[id] = ignored;
        } else {
          changed = true;
          const ranges = dateDismissalsAt(text, ignored);
          if (text !== undefined && ranges.length) next[id] = { text, ranges };
        }
      }
      return changed ? next : previous;
    });
  }, [blocks, language]);
  const selectionsRef = useRef(new Map<string, Range>());
  const [pendingMarks, setPendingMarks] = useState<Marks | undefined>(undefined);
  const pendingMarksRef = useRef<Marks | undefined>(undefined);
  pendingMarksRef.current = pendingMarks;

  const [syncGens, setSyncGens] = useState<Record<string, number>>({});
  const keyboardHeight = useKeyboardState(state => state.height);
  const keyboardVisible = keyboardHeight > 0;
  const [editing, setEditing] = useState(!original && !book.readOnly);
  const titleInputRef = useRef<TextInput>(null);

  const [tool, setTool] = useState<Tool>();
  const [insertOpen, setInsertOpen] = useState(false);
  const [linkTarget, setLinkTarget] = useState<BlockTarget>();
  const [boardId, setBoardId] = useState<string>();
  const [variablePreview, setVariablePreview] = useState<{ body: string; base?: VariableBook; view: VariableBook }>();
  const savedBody = remote?.body ?? original?.body;
  useEffect(() => {
    if (draft.body === savedBody || (!mayContainVariableSyntax(draft.body) && !mayContainVariableSyntax(savedBody ?? ''))) {
      setVariablePreview(undefined);
      return;
    }
    let current = true;
    const timer = setTimeout(() => {
      void execute({ op: 'previewVariables', bookId: book.id, id: draft.id, title: draft.title, body: draft.body })
        .then((view: VariableBook) => { if (current) setVariablePreview({ body: draft.body, base: savedVariables, view }); })
        .catch(() => { if (current) setVariablePreview(undefined); });
    }, 140);
    return () => { current = false; clearTimeout(timer); };
  }, [book.id, draft.body, draft.id, draft.title, savedBody, savedVariables]);
  const variableView = variablePreview?.body === draft.body && variablePreview.base === savedVariables
    ? variablePreview.view : savedVariables;
  const variableLines = variableView?.notes[draft.id ?? ''];
  const rawVariableLines = useMemo(() => draft.body.split('\n'), [draft.body]);
  const pendingVariableJump = useRef<VariableChange | { noteId: string; line: number } | undefined>(undefined);
  const [finishPending, setFinishPending] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState(false);
  const [highlight, setHighlight] = useState(session.line);
  const [selectedVariable, setSelectedVariable] = useState(session.variableColumn);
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
  const pendingVoiceTranscripts = useRef(new Set<string>());
  const latest = useRef(session);
  latest.current = session;
  const live = !!original && book.connected;

  const transcribeSavedRecordings = useCallback((note: Note) => {
    for (const media of note.media) {
      if (pendingVoiceTranscripts.current.delete(media.id) && !media.transcript?.trim()) {
        requestNoteTranscription(note.id, media, language);
      }
    }
  }, [language]);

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
          transcribeSavedRecordings(updated);
        } else setSaveError(true);
      })().finally(() => { writing.current = undefined; });
    }, 700);
    return () => clearInterval(timer);
  }, [live, dirty, saving, book.readOnly, saveError, mutate, acknowledge, transcribeSavedRecordings]);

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

  const toggleLinkPreview = useCallback((id: string, index: number, expected: WebLink) => {
    if (saving || !socialPreviewSource(expected)) return;
    const current = blocksRef.current;
    const block = current.find(item => item.id === id);
    if (block?.type !== 'text') return;
    const run = block.runs[index];
    if (run?.type !== 'link' || !('kind' in run.link) || run.link.kind !== 'web'
      || run.link.url !== expected.url || !!run.link.compact !== !!expected.compact) return;
    if (book.readOnly) {
      const key = JSON.stringify([id, index, expected.url, !!expected.compact]);
      setPreviewOverrides(previous => ({ ...previous, [key]: !(previous[key] ?? expected.compact) }));
      return;
    }
    const runs = block.runs.slice();
    runs[index] = { type: 'link', link: { ...run.link, compact: !run.link.compact } };
    commitBlocks(current.map(item => item === block ? { ...block, runs } : item));
  }, [saving, book.readOnly, commitBlocks]);

  const isLinkCompact = useCallback((id: string, index: number, link: WebLink) =>
    previewOverrides[JSON.stringify([id, index, link.url, !!link.compact])] ?? !!link.compact, [previewOverrides]);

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
          const listBottom = cy + ch - 10;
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
    setEditing(true);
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
    titleInputRef.current?.blur();
    inputRefs.current.forEach(input => input.blur());
    Keyboard.dismiss();
    setEditing(false);
    setInsertOpen(false);
    setFocusedBlockId(undefined);
    setPendingMarks(undefined);
  }, []);

  useEffect(() => {
    if (keyboardHeight > 0 && !tool) ensureBlockVisible();
  }, [keyboardHeight, tool, ensureBlockVisible]);

  const onFocusBlock = useCallback((id: string) => {
    setEditing(true);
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

  const openLinkSearch = () => {
    if (readOnly) return;
    setLinkTarget(getActiveTarget());
    endEdit();
  };

  const closeLinkSearch = () => {
    if (linkTarget) focusBlock(linkTarget.blockId, linkTarget.selection.start, linkTarget.selection.end);
    setLinkTarget(undefined);
  };

  const pickLink = (note: Note, line: number) => {
    if (!linkTarget || note.bookId !== book.id || readOnly) return;
    const source = blocksRef.current.find(block => block.id === linkTarget.blockId);
    if (source?.type !== 'text') {
      setLinkTarget(undefined);
      return;
    }
    const raw = line ? note.body.split('\n')[line - 1] : '';
    if (raw === undefined) return;
    const local = note.id === (draft.id ?? draftSearchId);
    const privateTarget = note.hidden && !original?.hidden;
    const label = privateTarget ? t('Prywatna notatka', 'Private note')
      : lineLabel(note, raw, language) || note.title.trim() || t('Bez tytułu', 'Untitled');
    const link = positionLink(local ? draft.id ?? '' : note.id, line, raw, label);
    if (privateTarget) link.anchor = '';
    const { block, caretOffset } = applyNoteLink(source, linkTarget.selection, link, language);
    setLinkTarget(undefined);
    commitBlocks(blocksRef.current.map(item => item.id === block.id ? block : item));
    bumpSyncGen(block.id);
    focusBlock(block.id, caretOffset);
  };

  const activeMarks = useMemo(() => {
    if (!activeBlock) return {};
    return marksAtSelection(activeBlock.runs, activeSelection, language, pendingMarks);
  }, [activeBlock, activeSelection, language, pendingMarks]);

  const activeDateSpan = useMemo(() => {
    if (!activeBlock) return undefined;
    return dateAtSelection(activeBlock.runs, activeSelection, language);
  }, [activeBlock, activeSelection, language]);
  const datesAtSelection = useCallback((block: TextBlock, selection: Range) => {
    if (focusedDates?.block !== block) return;
    return hideIgnoredDates(focusedDates.matches, focusedDates.text, ignoredDates[block.id])
      .find(range => range.start <= selection.start && (selection.end <= range.end
        || (selection.start === selection.end && focusedDates.text.slice(range.end, selection.end) === ' ')));
  }, [focusedDates, ignoredDates]);
  const activeDateSuggestion = activeBlock && !activeDateSpan
    ? datesAtSelection(activeBlock, activeSelection) : undefined;

  const ignoreDateSuggestion = () => {
    if (!activeBlock || !focusedDates || !activeDateSuggestion) return;
    const { id } = activeBlock;
    const { text } = focusedDates;
    const { start, end } = activeDateSuggestion;
    setIgnoredDates(prev => ({
      ...prev,
      [id]: { text, ranges: [...dateDismissalsAt(text, prev[id]), { start, end }] },
    }));
  };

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

  const acceptDateSuggestion = () => {
    if (!activeBlock || !activeDateSuggestion) return;
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.indexOf(activeBlock);
    if (index < 0) return;
    const result = applyDateToBlock(activeBlock, activeDateSuggestion, activeDateSuggestion.tag, language, true);
    const next = [...currentBlocks];
    next[index] = result.block;
    commitBlocks(next);
    bumpSyncGen(activeBlock.id);
    focusBlock(activeBlock.id, result.caretOffset);
  };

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
        bumpSyncGen(block.id);
      }
    }
    closeTool();
  }, [tool, language, commitBlocks, closeTool, bumpSyncGen]);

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

  const openBoard = useCallback((media: Media) => {
    endEdit();
    setBoardId(media.id);
  }, [endEdit]);

  const addBoard = () => {
    const board: Board = { columns: [t('Do zrobienia', 'To do'), t('W toku', 'In progress'), t('Gotowe', 'Done')]
      .map(title => ({ id: randomUUID(), title, cards: [] })) };
    const media: Media = { id: randomUUID(), kind: 'kanban', title: 'Kanban', files: [], text: JSON.stringify(board) };
    insertMediaBlock(media, getActiveTarget());
    openBoard(media);
  };

  const updateBoard = useCallback((apply: (board: Board) => Board, attached?: Media) => {
    const current = latest.current.draft.media;
    const media = current.find(item => item.id === boardId);
    if (!media || readOnly) return;
    const previous = readBoard(media);
    const board = apply(previous);
    const kept = canvasIds(board);
    const removed = canvasIds(previous);
    const next = current.filter(item => (!removed.has(item.id) || kept.has(item.id)) && item.id !== attached?.id)
      .map(item => item.id === boardId ? { ...item, text: JSON.stringify(board) } : item);
    patch({ media: attached ? [...next, attached] : next });
  }, [boardId, patch, readOnly]);

  const openCanvas = useCallback((media?: Media, card?: string) => {
    const scene = !readOnly ? editableScene(media) : undefined;
    if (scene) openTool({ type: 'canvas', target: !card && !media ? getActiveTarget() : undefined, card, media, scene });
    else if (media) showStory(media, 0);
  }, [readOnly, openTool, showStory, getActiveTarget]);

  const saveCanvas = (media: Media) => {
    if (tool?.type !== 'canvas' || readOnly) return false;
    const total = otherBytes + mediaBytes(latest.current.draft.media.filter(item => item.id !== media.id)) + mediaBytes([media]);
    if (total > maxBytes) {
      Alert.alert(t('Brak miejsca na canvas', 'Canvas storage limit reached'));
      return false;
    }
    const cardId = tool.card;
    if (cardId) updateBoard(board => ({ columns: board.columns.map(column => ({ ...column,
      cards: column.cards.map(card => card.id === cardId ? { ...card, canvasId: media.id } : card),
    })) }), media);
    else if (tool.target) insertMediaBlock(media, tool.target);
    else patch({ media: latest.current.draft.media.map(item => item.id === media.id ? media : item) });
    return true;
  };

  const removeBoard = () => {
    const media = latest.current.draft.media.find(item => item.id === boardId);
    if (!media || readOnly) return;
    const attached = canvasIds(readBoard(media));
    commitBlocks(blocksRef.current.filter(block => block.type !== 'media' || block.mediaId !== boardId),
      latest.current.draft.media.filter(item => item.id !== boardId && !attached.has(item.id)));
    setBoardId(undefined);
  };

  const addMedia = useCallback((media: Media) => {
    if (tool?.type !== 'album') return;
    if (tool.album) {
      patch({ media: latest.current.draft.media.map(item => item.id === media.id ? media : item) });
    } else {
      insertMediaBlock(media, tool.target);
    }
    closeTool();
  }, [tool, patch, insertMediaBlock, closeTool]);

  const handleVoiceReady = useCallback((media: Media, recorded: boolean) => {
    if (recorded) pendingVoiceTranscripts.current.add(media.id);
    insertMediaBlock(media, getActiveTarget());
  }, [insertMediaBlock, getActiveTarget]);

  const dictatedTarget = useRef<{ target: BlockTarget; block?: RichBlock } | undefined>(undefined);
  const handleDictationStart = useCallback(() => {
    dictatedTarget.current = undefined;
    if (blocksRef.current.some(block => block.type === 'text')) {
      const target = getActiveTarget();
      dictatedTarget.current = { target, block: blocksRef.current.find(block => block.id === target.blockId) };
    }
    setEditing(true);
  }, [getActiveTarget]);

  const handleDictationReady = useCallback((text: string) => {
    const last = dictatedTarget.current;
    const target = last && last.block && blocksRef.current.includes(last.block) ? last.target : getActiveTarget();
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === target.blockId);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;
    const res = insertRichTextAt(block, target.selection, text, language, true);
    dictatedTarget.current = { target: { blockId: block.id, selection: caret(res.caretOffset) }, block: res.block };
    const nextBlocks = [...currentBlocks];
    nextBlocks[index] = res.block;
    selectionsRef.current.set(block.id, caret(res.caretOffset));
    setFocusedBlockId(block.id);
    setActiveSelection(caret(res.caretOffset));
    setPendingMarks(undefined);
    pendingFocusRef.current = { id: block.id, start: res.caretOffset, end: res.caretOffset };
    commitBlocks(nextBlocks);
    bumpSyncGen(block.id);
    ensureBlockVisible(block.id);
  }, [getActiveTarget, language, commitBlocks, bumpSyncGen, ensureBlockVisible]);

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
    onDictationStart: handleDictationStart,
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
    if (!dirty || book.readOnly) return close(undefined, pendingVariableJump.current);
    setSaving(true);
    const currentDraft = latest.current.draft;
    const value = asCopy && original && !original.hidden
      ? { ...currentDraft, id: undefined, revision: undefined, title: `${currentDraft.title} · ${t('kopia', 'copy')}` }
      : currentDraft;
    const result = await mutate(saveCommand(value, asCopy ? undefined : original));
    if (result) {
      const saved = result.notes.find(note => note.id === (result.createdId ?? value.id));
      if (saved) transcribeSavedRecordings(saved);
      close(result.createdId, pendingVariableJump.current);
    } else {
      pendingVariableJump.current = undefined;
      setSaving(false);
      setSaveError(true);
    }
  }, [saving, endEdit, dirty, book.readOnly, close, original, t, mutate, transcribeSavedRecordings]);

  useEffect(() => {
    if (finishPending) { setFinishPending(false); void done(); }
  }, [finishPending, done]);

  const followLink = useCallback((link: NoteLink) => {
    if ('kind' in link && link.kind === 'web') {
      void Linking.openURL(link.url).catch(() => Alert.alert(t('Nie można otworzyć linku', 'Could not open link')));
      return;
    }
    const { draft } = latest.current;
    const local = !link.noteId || link.noteId === draft.id;
    const note = local ? draft : notes.find(note => note.id === link.noteId && note.bookId === draft.bookId);
    const targetLine = 'heading' in link
      ? resolveHeading(link, draft, notes, language)?.line
      : note && Math.max(0, resolvePosition(link, note.body) - 1);
    if (targetLine === undefined) {
      Alert.alert(t('Miejsce w notatce jest niedostępne', 'Note location unavailable'));
      return;
    }
    if (!local) {
      pendingVariableJump.current = { noteId: link.noteId, line: targetLine };
      void done();
      return;
    }
    endEdit();
    setTool(undefined);
    setBoardId(undefined);
    setSelectedVariable(undefined);
    setHighlight(targetLine + 1);
    jumped.current = false;
    stopSeeking();
    requestAnimationFrame(() => seekLine(targetLine));
  }, [notes, language, t, done, endEdit, stopSeeking, seekLine]);

  const finishEditor = async () => {
    if (voiceCapture.dictating) {
      await voiceCapture.finishDictation();
      setFinishPending(true);
    } else {
      void done();
    }
  };

  useBack(() => {
    if (voiceCapture.active) voiceCapture.cancel();
    else if (linkTarget) closeLinkSearch();
    else if (tool) closeTool();
    else if (boardId) setBoardId(undefined);
    else if (insertOpen) setInsertOpen(false);
    else void done();
  });

  const discard = () => {
    Alert.alert(t('Odrzucić zmiany?', 'Discard changes?'), undefined, [
      { text: t('Wróć do edycji', 'Keep editing'), style: 'cancel' },
      { text: t('Odrzuć', 'Discard'), style: 'destructive', onPress: () => close() },
    ]);
  };

  const openVariable = useCallback((names: string[]) => {
    endEdit();
    setTool({ type: 'variable', names });
  }, [endEdit]);

  const jumpVariable = (entry: VariableChange) => {
    if (entry.noteId === (draft.id ?? '')) {
      setTool(undefined);
      jumped.current = false;
      setHighlight(entry.line + 1);
      setSelectedVariable(entry.chip.start);
      seekLine(entry.line);
    } else {
      pendingVariableJump.current = entry;
      setTool(undefined);
      void done();
    }
  };

  const activeVariableIndex = blocks.findIndex(b => b.id === focusedBlockId);
  const activeVariableBlock = blocks[activeVariableIndex];
  const variableProjection = activeVariableBlock?.type === 'text' ? projectBlock(activeVariableBlock.runs, language) : undefined;
  const variableText = variableProjection?.text ?? '';
  const variableProse = variableProjection ? withoutLinkLabels(variableProjection) : '';
  const completion = !readOnly && activeSelection.start === activeSelection.end
    ? completionAt(variableProse, activeSelection.end) : undefined;
  const variableChoices = completion && variableView
    ? Object.entries(variableView.values)
      .filter(([name]) => name.toLowerCase().startsWith(completion.prefix.toLowerCase()) && name !== completion.prefix)
      .slice(0, 6) : [];
  const projectedVariables = activeVariableBlock?.type === 'text' ? projectVariables(
    variableProse, variableLines?.[activeVariableIndex], rawVariableLines[activeVariableIndex],
  ) : [];
  const activeVariable = projectedVariables.find(chip => activeSelection.end >= chip.start && activeSelection.end < chip.end)
    ?? projectedVariables.find(chip => activeSelection.end === chip.end);

  const acceptVariable = (name: string) => {
    if (!completion || activeVariableBlock?.type !== 'text') return;
    const replacement = '$' + name;
    const updated = variableText.slice(0, completion.start) + replacement + variableText.slice(completion.end);
    const result = applyVisibleEdit(activeVariableBlock, updated, language, completion, marksAtSelection(activeVariableBlock.runs, completion, language));
    commitBlocks(blocksRef.current.map(block => block.id === activeVariableBlock.id ? result.block : block));
    bumpSyncGen(activeVariableBlock.id);
    focusBlock(activeVariableBlock.id, completion.start + replacement.length);
  };

  const chooseVariable = () => {
    const target = blocksRef.current.some(block => block.type === 'text') ? getActiveTarget() : undefined;
    openTool({ type: 'variablePicker', target, resumeEditing: editing && !!focusedBlockIdRef.current });
  };

  const applyPickedVariable = (source: string) => {
    if (tool?.type !== 'variablePicker' || readOnly) return;
    const target = tool.target && blocksRef.current.some(block => block.id === tool.target?.blockId)
      ? tool.target : getActiveTarget();
    const currentBlocks = blocksRef.current;
    const block = currentBlocks.find(item => item.id === target.blockId);
    if (block?.type !== 'text') return;
    const text = projectBlock(block.runs, language).text;
    const start = Math.min(target.selection.start, text.length);
    const end = Math.min(target.selection.end, text.length);
    const replacement = spaceVariableInsertion(source, text.slice(0, start), text.slice(end));
    const range = { start, end };
    const result = applyVisibleEdit(block, text.slice(0, start) + replacement + text.slice(end), language, range);
    commitBlocks(currentBlocks.map(item => item.id === block.id ? result.block : item));
    bumpSyncGen(block.id);
    closeTool();
    focusBlock(block.id, result.caretOffset);
  };

  const closeVariablePicker = () => {
    closeTool();
    if (tool?.type === 'variablePicker' && tool.resumeEditing && tool.target) {
      const { blockId, selection } = tool.target;
      focusBlock(blockId, selection.start, selection.end);
    }
  };

  const boardMedia = boardId ? mediaById.get(boardId) : undefined;
  const boardChoices = useCallback((note: string, heading: string) =>
    headingChoices(draft, notes, note, heading, -1, t('Bez tytułu', 'Untitled'), language),
  [draft, notes, t, language]);

  const firstTextIndex = useMemo(() => blocks.findIndex(b => b.type === 'text'), [blocks]);
  const isOnlyEmpty = blocks.length === 1 && blocks[0].type === 'text' && blocks[0].runs.length === 0 && blocks[0].kind === 'paragraph';

  const highlightedDateOffset = useMemo(() => {
    if (!highlight || highlight <= 0 || session.column === undefined) return undefined;
    const rawLine = draft.body.split('\n')[highlight - 1];
    if (!rawLine) return undefined;
    return mapRawColumnToVisible(rawLine, session.column, language);
  }, [highlight, session.column, draft.body, language]);

  const insertMenu = insertOpen ? (<View style={{ position: 'absolute', right: editing ? 14 : undefined, left: editing ? undefined : pageInset, bottom: editing ? 2 : 65, width: 166, padding: 5,
          borderRadius: 16, backgroundColor: c.sheet, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line,
          elevation: 8, shadowColor: '#000', shadowOpacity: 0.12, shadowRadius: 14, shadowOffset: { width: 0, height: 5 } }}>
          {([
            ['code-slash-outline', t('Zmienna', 'Variable'), chooseVariable],
            ['images-outline', t('Zdjęcia', 'Photos'), () => openTool({ type: 'album', target: getActiveTarget() })],
            ['calendar-clear-outline', t('Data', 'Date'), chooseDate],
            ['pencil-outline', 'Canvas', () => openCanvas()],
            ['grid-outline', 'Kanban', addBoard],
            ['document-text-outline', 'PDF', () => void attachPdf()],
          ] as [IconName, string, () => void][]).map(([icon, label, action]) =>
            <Pressable key={label} accessibilityRole="button" onPress={() => { setInsertOpen(false); action(); }}
              style={({ pressed }) => [styles.row, { minHeight: 44, paddingHorizontal: 10, gap: 8, borderRadius: 10,
                backgroundColor: pressed ? c.wash : action === chooseVariable ? c.tint : undefined }]}>
              {action === chooseVariable
                ? <MaterialCommunityIcons accessible={false} name="brain" size={18} color={c.accent} />
                : <Icon name={icon} size={18} color={c.dim} />}
              <Txt style={{ fontSize: 14, fontWeight: '600', color: action === chooseVariable ? c.accent : c.ink }}>{label}</Txt>
            </Pressable>)}
        </View>) : null;

  return (
    <>
    <Layer keyboard={!tool}>
      <View style={styles.top}>
        <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={finishEditor} disabled={saving} size={20} color={c.dim} />
        {original?.hidden && <Icon name="lock-closed-outline" size={15} color={c.dim} />}
        <Txt muted numberOfLines={1} style={[styles.grow, styles.small]}>
          {book.name}
        </Txt>
        {dirty && !book.readOnly && (
          <Action label={t('Odrzuć zmiany', 'Discard changes')} icon="arrow-undo-outline" disabled={saving} onPress={discard} />
        )}
        <Button label={saving ? t('Zapisuję…', 'Saving…') : t('Gotowe', 'Done')} onPress={finishEditor} disabled={saving} />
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
          contentContainerStyle={{ paddingHorizontal: pageInset, paddingTop: 31, paddingBottom: editing ? 12 : 110 }}
          ListHeaderComponent={
            <View style={[styles.row, { marginBottom: 24, gap: 8, alignItems: 'flex-start', backgroundColor: highlight === 0 ? c.tint : undefined, borderRadius: 10 }]}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('Zmień emoji', 'Change emoji')}
                disabled={readOnly}
                style={[styles.center, { height: 42, minWidth: 37, marginLeft: -2 }]}
                onPress={() => openTool({ type: 'emoji' })}>
                {draft.emoji ? <Txt style={{ fontSize: 34, includeFontPadding: false }}>{draft.emoji}</Txt> : <Icon name="happy-outline" color={c.dim} size={28} />}
              </Pressable>
              <TextInput
                ref={titleInputRef}
                style={[styles.title, styles.grow, typeface('700'), { color: c.ink, paddingVertical: 0, lineHeight: 40, includeFontPadding: false }]}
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
                onFocus={() => { setEditing(true); setFocusedBlockId(undefined); setHighlight(undefined); setPendingMarks(undefined); }}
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
            const previews = item.type === 'text' ? item.runs.flatMap((run, runIndex) => {
              if (run.type !== 'link' || !('kind' in run.link) || run.link.kind !== 'web') return [];
              const link = run.link;
              const source = socialPreviewSource(link);
              if (!source) return [];
              const key = `${runIndex}:${source.endpoint}`;
              if (!isLinkCompact(item.id, runIndex, link)) return [<SocialPreview key={key} link={link} source={source}
                open={() => followLink(link)}
                collapse={!saving ? () => toggleLinkPreview(item.id, runIndex, link) : undefined} />];
              if (focusedBlockId !== item.id || readOnly) return [];
              return [<Pressable key={key} accessibilityRole="button"
                accessibilityLabel={t('Rozwiń podgląd', 'Expand preview')}
                onPress={() => toggleLinkPreview(item.id, runIndex, link)}
                onLongPress={() => followLink(link)}
                style={[styles.row, { alignSelf: 'flex-start', marginTop: 3, borderRadius: 8, minHeight: 28,
                  paddingHorizontal: 8, gap: 5, backgroundColor: c.tint }]}>
                <Icon name="expand-outline" size={13} color={c.accent} />
                <Txt style={{ fontSize: 12, color: c.accent }}>{linkLabel(link)}</Txt>
              </Pressable>];
            }) : [];
            return (
              <>
                <BlockRow
                  block={item}
                  index={index}
                  isFirstText={index === firstTextIndex}
                  isOnlyEmpty={isOnlyEmpty}
                  readOnly={readOnly}
                  syncGen={syncGens[item.id] ?? 0}
                  highlighted={isHighlighted}
                  selectedDateStart={isHighlighted ? highlightedDateOffset : undefined}
                  ignoredDates={ignoredDates[item.id]}
                  focused={focusedBlockId === item.id}
                  variables={variableLines?.[index]}
                  variableRawLine={rawVariableLines[index]}
                  selectedVariable={isHighlighted ? selectedVariable : undefined}
                  onVariable={openVariable}
                  onLink={followLink}
                  onToggleLinkPreview={toggleLinkPreview}
                  isLinkCompact={isLinkCompact}
                  onEditBlock={focusBlock}
                  onFocusedDates={setFocusedDates}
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
                  onBoard={openBoard}
                  onCanvas={openCanvas}
                  onRemoveMedia={removeMedia}
                  onConvertAudioToText={handleConvertAudioToText}
                  onSetAudioPolicy={handleSetAudioPolicy}
                />
                {previews.length > 0 && <View style={{ marginLeft: item.type === 'text' &&
                  (item.kind === 'task' || item.kind === 'bullet') ? 28 : 0 }}>
                  {previews}
                </View>}
              </>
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
        {insertOpen && <>
          <Pressable style={StyleSheet.absoluteFill} onPress={() => setInsertOpen(false)}
            accessibilityLabel={t('Zamknij menu wstawiania', 'Close insert menu')} />
          {insertMenu}
        </>}
      </View>

      {!book.readOnly && editing && !tool && !insertOpen && !voiceCapture.active && activeDateSuggestion && (
        <View style={[styles.row, {
          alignSelf: 'center', marginBottom: 8, padding: 4, gap: 4, borderRadius: 13,
          backgroundColor: c.sheet, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line,
        }]}>
          <Pressable accessibilityRole="button"
            accessibilityLabel={t('Zamień na znacznik daty', 'Convert to date tag')}
            onPress={acceptDateSuggestion} disabled={saving}
            style={[styles.row, { gap: 7, minHeight: 40, paddingHorizontal: 10, borderRadius: 9, backgroundColor: c.tint }]}>
            <Icon name="calendar-clear-outline" size={16} color={c.accent} />
            <Txt style={{ color: c.accent, fontWeight: '600' }}>
              {formatDatePill(activeDateSuggestion.tag, language).trim()}
            </Txt>
          </Pressable>
          <Button quiet label={t('Odrzuć', 'Dismiss')} onPress={ignoreDateSuggestion} disabled={saving} />
        </View>
      )}

      {!book.readOnly && editing && !tool && (

        <View
          onLayout={voiceCapture.onToolbarLayout}
          pointerEvents={saving ? 'none' : 'auto'}
          style={[
            styles.row, styles.capsule,
            {
              marginHorizontal: 12,
              marginBottom: 8,
              padding: 4,
              gap: 0,
              borderColor: c.line,
              backgroundColor: c.sheet,
            },
          ]}>
          <ScrollView
            horizontal
            keyboardShouldPersistTaps="always"
            showsHorizontalScrollIndicator={false}
            contentContainerStyle={[styles.row, { gap: 0 }]}>
            <ToolbarToggle
              active={activeBlock?.kind === 'task'}
              icon="list-checks"
              label={t('Zadanie', 'Task')}
              onPress={() => applyBlockStyle('task')}
            />
            <ToolbarToggle
              active={activeBlock?.kind === 'bullet'}
              icon="list"
              label={t('Lista', 'Bullets')}
              onPress={() => applyBlockStyle('bullet')}
            />
            <ToolbarToggle
              active={activeBlock?.kind === 'heading'}
              label={t('Nagłówek', 'Heading')}
              icon="text-h-two"
              onPress={() => applyBlockStyle('heading')}
            />
            <View style={{ width: StyleSheet.hairlineWidth, height: 22, backgroundColor: c.line, marginHorizontal: 2 }} />
            <ToolbarToggle
              active={!!activeMarks.bold}
              label={t('Pogrubienie', 'Bold')}
              icon="text-b"
              onPress={() => applyInlineMark('bold')}
            />
            <ToolbarToggle
              active={!!activeMarks.italic}
              label={t('Kursywa', 'Italic')}
              icon="text-italic"
              onPress={() => applyInlineMark('italic')}
            />
            <ToolbarToggle
              active={!!activeMarks.strike}
              label={t('Przekreślenie', 'Strike')}
              icon="text-strikethrough"
              onPress={() => applyInlineMark('strike')}
            />
          </ScrollView>
          <View style={{ width: StyleSheet.hairlineWidth, height: 22, backgroundColor: c.line }} />
          {voiceCapture.trigger}
          <ToolbarToggle active={!!linkTarget} icon="link-outline" label={t('Wstaw link', 'Insert link')} onPress={openLinkSearch} />
          <ToolbarToggle active={insertOpen || !!activeDateSpan} icon="add" label={t('Wstaw', 'Insert')}
            onPress={() => setInsertOpen(value => !value)} />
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
      )}

      {editing && !tool && !insertOpen && !voiceCapture.active && (variableChoices.length > 0 || projectedVariables.length > 0) &&
        <View style={{ paddingHorizontal: pageInset, paddingVertical: 5, backgroundColor: c.sheet }}>
          {variableChoices.length > 0 && <View style={{ gap: 4 }}>
            <Txt muted style={styles.small}>{t('Zmienne notatnika', 'Notebook variables')}</Txt>
            <ScrollView horizontal keyboardShouldPersistTaps="always" showsHorizontalScrollIndicator={false}
            contentContainerStyle={{ gap: 7 }}>
            {variableChoices.map(([name, value]) => <Pressable key={name} accessibilityRole="button"
              onPress={() => acceptVariable(name)} style={[styles.row, { minHeight: 44, borderRadius: 9, backgroundColor: c.tint, paddingHorizontal: 9, gap: 7 }]}>
              <Txt style={{ color: c.accent }}>{'$' + name}</Txt><Txt numberOfLines={1} style={{ maxWidth: 140, fontWeight: '700' }}>{valueLabel(value)}</Txt>
            </Pressable>)}
            </ScrollView>
          </View>}
          {projectedVariables.length > 0 && <ScrollView horizontal keyboardShouldPersistTaps="always" showsHorizontalScrollIndicator={false}
            contentContainerStyle={[styles.row, { gap: 8 }]}>
            {projectedVariables.map(chip => <InlineVariable key={chip.start} chip={chip} open={openVariable} />)}
            {activeVariable?.problem && <Txt muted style={styles.small}>{variableProblem(activeVariable.problem, t)}</Txt>}
          </ScrollView>}
        </View>}

      {!readOnly && !editing && !tool && !voiceCapture.active &&
        <View style={[styles.row, styles.capsule, { position: 'absolute', bottom: 12, alignSelf: 'center', gap: 2, padding: 4, backgroundColor: c.sheet, borderColor: c.line }]}>
          <ToolbarToggle active={!!linkTarget} icon="link-outline" label={t('Wstaw link', 'Insert link')} onPress={openLinkSearch} />
          <ToolbarToggle active={insertOpen} icon="add" label={t('Wstaw', 'Insert')}
            onPress={() => setInsertOpen(value => !value)} />
          <Button icon="chatbox-ellipses-outline" quiet label={t('Dyktuj', 'Dictate')}
            style={{ paddingHorizontal: 12, borderRadius: 22 }} onPress={voiceCapture.startDictation} />
          <Button icon="mic-outline" label={t('Nagraj', 'Record')}
            style={{ paddingHorizontal: 15, borderRadius: 22 }} onPress={voiceCapture.startVoice} />
        </View>}

      {!book.readOnly && voiceCapture.overlay}

      {book.readOnly && <Txt muted style={{ textAlign: 'center', padding: 12 }}>{t('Tylko odczyt', 'Read only')}</Txt>}
      {linkTarget && <Search data={{ books: [book], notes }} book={book} destinations={{ draft, pick: pickLink }} close={closeLinkSearch} />}
      {tool?.type === 'variablePicker' && <VariablePicker book={book.name} values={variableView?.values} insert={applyPickedVariable} close={closeVariablePicker} />}
      {tool?.type === 'variable' && <VariableHistory view={variableView} names={tool.names} jump={jumpVariable} close={closeTool} />}
      {tool?.type === 'date' && <DateSheet value={tool.tag} allowRemove={!!tool.tag} apply={applyDate} close={closeTool} />}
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
      {boardMedia && <Kanban board={readBoard(boardMedia)} title={draft.title} media={draft.media} readOnly={readOnly}
        close={() => setBoardId(undefined)} update={updateBoard} choices={boardChoices} openHeading={followLink}
        openCanvas={(card, media) => openCanvas(media, card)} remove={removeBoard} />}
      {tool?.type === 'canvas' && <Canvas key={tool.media?.id ?? tool.card ?? 'new'} media={tool.media}
        scene={tool.scene} close={closeTool} save={saveCanvas} />}
    </>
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
          width: 34,
          height: 42,
          borderRadius: 20,
          backgroundColor: active ? c.tint : 'transparent',
          opacity: pressed ? 0.55 : 1,
        },
      ]}>
      <Icon name={icon} color={active ? c.accent : c.ink} size={20} />
    </Pressable>
  );
}
