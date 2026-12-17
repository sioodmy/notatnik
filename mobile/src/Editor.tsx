import MaterialCommunityIcons from '@expo/vector-icons/MaterialCommunityIcons';
import { Canvas, editableScene } from './Canvas';
import { canEditCanvas } from './canvasPlatform';
import { Kanban } from './Kanban';
import { StashWidget } from './Stash';
import { readStash, stashAttachmentIds, type Stash } from './stashData';
import { canvasIds, readBoard, type Board } from './kanbanData';
import { Buffer } from 'buffer';
import { FormulaSheet } from './InlineFormula';
import { QueryPicker } from './QueryPicker';
import { querySizes, type TableQuery } from './tableQuery';
import { FormEditor, NoteForm, type SubmitResponse } from './NoteForm';
import { newForm, readForm, responseError, tableSources, type TableForm, type TableSource } from './formData';
import { NoteTable, TableEditor, type TableChange, type TableDate, type TableEdit } from './NoteTable';
import { maxBytes as maxTableBytes, readTable, validTable, type Table } from './tableData';
import { draftSearchId, feedLink, linkLabel, linkMarkup, positionLink, resolvePosition, validatePublicUrl, type FeedLink, type NoteLink, type PositionLink, type WebLink } from './noteLinks';
import { SocialPreview } from './SocialPreview';
import { socialPreviewSource } from './socialPreviews';
import { FlashcardEditor, Flashcards, type DeckChange, type DeckEdit } from './Flashcards';
import { readDeck, validTitle as validDeckTitle, type Deck } from './flashcardData';
import { FeedReader, type ReaderSource } from './FeedReader';
import { WebPreview } from './WebPreview';
import { FeedWidget } from './FeedWidget';
import { clearPrivateFeedMemory, probeFeedUrl, type Article, type Feed, type FeedItem } from './feeds';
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
  PanResponder,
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
import { today, type Tag } from './dates';
import { readRoutine } from './routineData';
import { RoutineCard, RoutineForm } from './RoutineWidget';
import { readPdf } from './files';
import { AlbumSheet, MediaBlock, type ShowStory } from './Media';
import { maxBytes, mediaBytes, saveCommand, type AudioPolicy, type Book, type Draft, type Media, type Mutate, type Note, type Routine, type RoutineItemEdit } from './model';
import { execute, renderPdfPage } from './native';
import { NotePreviewCard, Paragraph } from './NoteView';
import { PrivacyBadge } from './Privacy';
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
  headingLevel,
  hiddenBlocks,
  toggleParents,
  mapRawColumnToVisible,
  marksAtSelection,
  newBlockId,
  moveWidget,
  normalizeRuns,
  parseBlockLine,
  parseDocument,
  projectBlock,
  withoutLinkLabels,
  resolveQueries,
  revealBlock,
  replaceBlockWithSplit,
  serializeBlock,
  shiftBlockDepth,
  splitRunsAt,
  splitBlockOnEnter,
  swapWidgets,
  toggleBlockKind,
  toggleDisclosure as applyDisclosure,
  toggleInlineMark,
  type Mark,
  type Marks,
  type MediaDocBlock,
  type RichBlock,
  type TextBlock,
} from './richText';
import { transcriptParagraphs } from './transcript';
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

type PreviewLink = WebLink | FeedLink | PositionLink;

const isCompact = (link: PreviewLink) => link.kind === 'position' ? !link.preview : !!link.compact;
const previewKey = (id: string, run: number, link: PreviewLink) => JSON.stringify([id, run, linkMarkup(link)]);

type BlockTarget = { blockId: string; selection: Range };
type BlockDateSuggestions = { block: TextBlock; text: string; matches: DateSuggestion[] };
type Tool =
  | { type: 'date'; target: BlockTarget; tag?: Tag }
  | { type: 'album'; album?: Media; target: BlockTarget }
  | { type: 'canvas'; target?: BlockTarget; card?: string; media?: Media; scene: NonNullable<ReturnType<typeof editableScene>> }
  | { type: 'emoji' }
  | { type: 'query'; target: BlockTarget; query?: TableQuery }
  | { type: 'formula'; target: BlockTarget; source?: string }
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
  onToggleLinkPreview: (id: string, run: number, link: PreviewLink) => void;
  isLinkCompact: (id: string, run: number, link: PreviewLink) => boolean;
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
  onOpenDate?: (target: BlockTarget, tag: Tag) => void;
  onEditAlbum?: (media: Media) => void;
  onBoard: (media: Media) => void;
  onEditDeck: (id: string, edit: DeckEdit) => void;
  onEditRoutine: (id: string) => void;
  onCheckRoutine: (id: string, itemId: string, day: string, checked: boolean) => void;
  onOpenTable: (id: string) => void;
  onEditForm: (id: string) => void;
  onQuery?: (target: BlockTarget, query: TableQuery) => void;
  onFormula?: (target: BlockTarget, source: string) => void;
  formSources?: TableSource[];
  submitResponse?: SubmitResponse;
  onEditTable: (id: string, edit: TableEdit) => void;
  onPickTableDate: (date: TableDate) => void;
  onChangeTable: (id: string, ...args: Parameters<TableChange>) => boolean;
  onChangeStash: (id: string, apply?: (stash: Stash) => Stash, title?: string) => boolean;
  stashAttachments?: Media[];
  onCanvas: (media: Media) => void;
  onRemoveMedia?: (media: Media) => void;
  onConvertAudioToText?: (media: Media, plain?: boolean) => void;
  onSetAudioPolicy?: (media: Media, policy: AudioPolicy | null) => void;
  onWidgetGesture?: (mediaId: string, pageY: number, phase: 'start' | 'move' | 'end' | 'cancel') => void;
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
  onOpenDate,
  onEditAlbum,
  onBoard,
  onEditDeck,
  onEditRoutine,
  onCheckRoutine,
  onOpenTable,
  onEditForm,
  formSources,
  onQuery,
  onFormula,
  submitResponse,
  onEditTable,
  onPickTableDate,
  onChangeTable,
  onChangeStash,
  stashAttachments,
  onCanvas,
  onRemoveMedia,
  onConvertAudioToText,
  onSetAudioPolicy,
  onWidgetGesture,
}: BlockRowProps) {
  const { c, t, language } = useUI();
  const lastHeightRef = useRef(0);
  const widgetGesture = useRef(onWidgetGesture);
  widgetGesture.current = onWidgetGesture;
  const mediaId = block.type === 'media' ? block.mediaId : '';
  const widgetPan = useMemo(() => PanResponder.create({
    onStartShouldSetPanResponder: () => true,
    onPanResponderTerminationRequest: () => false,
    onPanResponderGrant: event => widgetGesture.current?.(mediaId, event.nativeEvent.pageY, 'start'),
    onPanResponderMove: event => widgetGesture.current?.(mediaId, event.nativeEvent.pageY, 'move'),
    onPanResponderRelease: () => widgetGesture.current?.(mediaId, 0, 'end'),
    onPanResponderTerminate: () => widgetGesture.current?.(mediaId, 0, 'cancel'),
  }), [mediaId]);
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
    const routine = readRoutine(media);
    return (
      <View
        ref={node => registerRow(block.id, node)}
        onLayout={onRowLayout}
        style={{ marginVertical: 9, backgroundColor: highlighted ? c.tint : undefined, borderRadius: 14 }}>
        <View style={[styles.row, { alignItems: 'flex-start' }]}>
        {!readOnly && onWidgetGesture && (media.kind !== 'sheet' || canEditCanvas) && <View accessibilityRole="button"
          accessibilityLabel={t('Przenieś widget', 'Move widget')} {...widgetPan.panHandlers}
          style={[styles.center, { width: 28, height: 36 }]}>
          <Icon name="reorder-three" size={18} color={c.dim} />
        </View>}
        <View style={styles.grow}>
        {routine ? <RoutineCard routine={routine} day={today()}
          edit={readOnly ? undefined : () => onEditRoutine(media.id)}
          check={readOnly ? undefined : (itemId, day, checked) => onCheckRoutine(media.id, itemId, day, checked)} /> : media.kind === 'flashcards' ? <Flashcards media={media}
          edit={readOnly ? undefined : edit => onEditDeck(media.id, edit)} /> : media.kind === 'form' ? <NoteForm media={media}
          sources={formSources ?? []} edit={readOnly ? undefined : () => onEditForm(media.id)}
          submit={readOnly ? undefined : submitResponse} /> : media.kind === 'table' ? <NoteTable media={media}
          open={() => onOpenTable(media.id)}
          edit={readOnly ? undefined : edit => onEditTable(media.id, edit)}
          update={readOnly ? undefined : (apply, title) => onChangeTable(media.id, apply, title)}
          pickDate={onPickTableDate}
          remove={readOnly || !onRemoveMedia ? undefined : () => onRemoveMedia(media)} /> : media.kind === 'stash' ? <StashWidget
          media={media} attachments={stashAttachments ?? []}
          initiallyOpen={!original?.media.some(item => item.id === media.id)}
          update={readOnly ? undefined : apply => onChangeStash(media.id, apply)}
          rename={readOnly ? undefined : title => onChangeStash(media.id, undefined, title)} /> : <MediaBlock
          block={media}
          showStory={media.kind === 'sheet' ? () => onCanvas(media) : showStory}
          onBoard={() => onBoard(media)}
          note={original}
          writable={!readOnly}
          onConvertAudioToText={!readOnly && onConvertAudioToText ? plain => onConvertAudioToText(media, plain) : undefined}
          onSetAudioPolicy={!readOnly && onSetAudioPolicy ? policy => onSetAudioPolicy(media, policy) : undefined}
        />}
        {!readOnly && media.kind !== 'sheet' && media.kind !== 'kanban' && media.kind !== 'table' && media.kind !== 'flashcards' && media.kind !== 'form' && (
          <View style={[styles.row, { justifyContent: 'flex-end', marginTop: 4 }]}>
            {media.kind === 'album' && onEditAlbum && <Action icon="pencil-outline"
              label={t('Edytuj album', 'Edit album')} onPress={() => onEditAlbum(media)} color={c.dim} size={19} />}
            {onRemoveMedia && (
              <Action icon="trash-outline" label={routine ? t('Usuń rutynę', 'Remove routine')
                : media.kind === 'stash' ? t('Usuń Stash', 'Remove Stash') : t('Usuń załącznik', 'Remove attachment')}
                onPress={() => onRemoveMedia(media)} color={c.dim} />
            )}
          </View>
        )}
        </View>
        </View>
      </View>
    );
  }

  if (readOnly || (!focused && (variables?.length || block.runs.some(run =>
    run.type === 'link' || run.type === 'query' || run.type === 'formula' || run.type === 'date')))) {
    return (
      <View
        ref={node => registerRow(block.id, node)}
        onLayout={onRowLayout}
        style={{ backgroundColor: highlighted ? c.tint : undefined, borderRadius: 6, marginVertical: 2 }}>
        <Paragraph
          line={serializeBlock(block)}
          querySources={formSources}
          onFormula={onFormula ? (source, selection) => onFormula({ blockId: block.id, selection }, source) : undefined}
          onQuery={onQuery ? (q, selection) => onQuery({ blockId: block.id, selection }, q) : undefined}
          variables={variables}
          variableRawLine={variableRawLine}
          selectedVariable={selectedVariable}
          onVariable={onVariable}
          onLink={onLink}
          onExpandLink={(run, link) => onToggleLinkPreview(block.id, run, link)}
          onResizeNoteLink={(run, link) => onToggleLinkPreview(block.id, run, link)}
          isLinkCompact={(run, link) => isLinkCompact(block.id, run, link)}
          press={!readOnly ? () => onEditBlock(block.id, projection!.text.length) : undefined}
          toggle={!readOnly ? () => onToggleTaskBlock(block.id) : undefined}
          selectedTag={selectedDateStart}
          onDate={onOpenDate ? (tag, runIndex) => {
            const span = projection?.spans.find(span => span.runIndex === runIndex && span.type === 'date');
            if (span) onOpenDate({ blockId: block.id, selection: { start: span.start, end: span.end } }, tag);
          } : undefined}
        />
      </View>
    );
  }

  const isHeading = block.kind === 'heading';
  const isBullet = block.kind === 'bullet' && !block.disclosure;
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
    fontSize: isHeading ? (block.level === 1 ? 24 : block.level === 3 ? 18 : 21) : 17,
    lineHeight: isHeading ? (block.level === 1 ? 32 : block.level === 3 ? 26 : 29) : 27,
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
                      backgroundColor: span.query && !span.query.highlight ? undefined : selectedDateStart === span.start ? c.button : c.tint,
                      color: span.query && !span.query.highlight ? c.ink : selectedDateStart === span.start ? c.onButton : c.accent,
                      fontSize: span.query ? querySizes[span.query.size] : isHeading ? 17 : 15,
                      ...noteTypeface(span.query ? '700' : '600'),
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

  const [tool, setTool] = useState<Tool>();
  const [rawBlocks, setBlocks] = useState<RichBlock[]>(() => parseDocument(draft.body));
  const hasQueries = draft.body.includes('@?{');
  const needTables = tool?.type === 'query' || hasQueries || draft.media.some(item => item.kind === 'form');
  const placements = useMemo(() => needTables ? draft.body.split('\n').filter(l => l.trimStart().startsWith('!{')).join('\n') : '', [needTables, draft.body]);
  const formSources = useMemo(() => needTables
    ? tableSources({ ...draft, body: placements }, notes, !!original?.hidden) : [],
    [needTables, placements, draft.bookId, draft.id, draft.title, draft.media, notes, original?.hidden]);
  const blocks = useMemo(() => hasQueries ? rawBlocks.map(b => resolveQueries(b, formSources, language)) : rawBlocks,
    [rawBlocks, hasQueries, formSources, language]);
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

  const blockIndices = useMemo(() => new Map(blocks.map((block, index) => [block.id, index])), [blocks]);
  const serializedBlocks = useRef(new WeakMap<RichBlock, string>());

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
        const block = blocks[blockIndices.get(id) ?? -1];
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
  }, [blocks, blockIndices, language]);
  const selectionsRef = useRef(new Map<string, Range>());
  const [pendingMarks, setPendingMarks] = useState<Marks | undefined>(undefined);
  const pendingMarksRef = useRef<Marks | undefined>(undefined);
  pendingMarksRef.current = pendingMarks;

  const [syncGens, setSyncGens] = useState<Record<string, number>>({});
  const keyboardHeight = useKeyboardState(state => state.height);
  const keyboardVisible = keyboardHeight > 0;
  const [editing, setEditing] = useState(!original && !book.readOnly);
  const [contentsOpen, setContentsOpen] = useState(false);
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(() => new Set());
  const hidden = useMemo(() => collapsed.size ? hiddenBlocks(blocks, collapsed) : [], [blocks, collapsed]);
  const parents = useMemo(() => toggleParents(blocks), [blocks]);
  const visibleRows = useMemo(() => {
    const rows: { block: RichBlock; index: number }[] = [];
    blocks.forEach((block, index) => {
      if (!hidden[index]) rows.push({ block, index });
    });
    return rows;
  }, [blocks, hidden]);
  const titleInputRef = useRef<TextInput>(null);

  const [insertOpen, setInsertOpen] = useState(false);
  const [linkTarget, setLinkTarget] = useState<BlockTarget>();
  const [boardId, setBoardId] = useState<string>();
  const [routineEdit, setRoutineEdit] = useState<{ id: string } | { target: BlockTarget }>();
  const [deckEdit, setDeckEdit] = useState<{ id: string; edit: DeckEdit }>();
  const [fullTable, setFullTable] = useState<string>();
  const [formEdit, setFormEdit] = useState<string>();
  const [tableEdit, setTableEdit] = useState<{ id: string; edit: TableEdit }>();
  const [tableDate, setTableDate] = useState<TableDate>();
  const [reader, setReader] = useState<ReaderSource>();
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
  const hasVariableLines = !!variableLines;
  const rawVariableLines = useMemo(() => hasVariableLines ? draft.body.split('\n') : [], [draft.body, hasVariableLines]);
  const pendingVariableJump = useRef<VariableChange | { noteId: string; line: number } | undefined>(undefined);
  const [saving, setSaving] = useState(false);
  const [finishPending, setFinishPending] = useState(false);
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

  const scroll = useRef<FlatList<(typeof visibleRows)[number]>>(null);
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
  const draftMediaBytes = useMemo(() => mediaBytes(draft.media), [draft.media]);
  const available = maxBytes - otherBytes - draftMediaBytes;

  const writing = useRef<Promise<void> | undefined>(undefined);
  const pendingVoiceTranscripts = useRef(new Set<string>());
  const latest = useRef(session);
  latest.current = session;
  const notesById = useMemo(() => new Map(notes.filter(note => note.bookId === book.id).map(note => [note.id, note])), [notes, book.id]);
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
    // Edits replace changed blocks and retain the other objects.
    const cache = serializedBlocks.current;
    const serialized = safeBlocks.map(block => {
      const previous = cache.get(block);
      if (previous !== undefined) return previous;
      const line = serializeBlock(block);
      cache.set(block, line);
      return line;
    }).join('\n');
    lastSerializedRef.current = serialized;
    blocksRef.current = safeBlocks;
    setBlocks(safeBlocks);
    patch(nextMedia !== undefined ? { body: serialized, media: nextMedia } : { body: serialized });
  }, [patch]);

  const toggleLinkPreview = useCallback((id: string, index: number, expected: PreviewLink) => {
    if (saving) return;
    if (expected.kind === 'web' && !validatePublicUrl(expected.url)) return;
    const current = blocksRef.current;
    const block = current.find(item => item.id === id);
    if (block?.type !== 'text') return;
    const run = block.runs[index];
    if (run?.type !== 'link' || linkMarkup(run.link) !== linkMarkup(expected)) return;
    if (book.readOnly) {
      const key = previewKey(id, index, expected);
      setPreviewOverrides(previous => ({ ...previous, [key]: !(previous[key] ?? isCompact(expected)) }));
      return;
    }
    const runs = block.runs.slice();
    runs[index] = { type: 'link', link: expected.kind === 'position'
      ? { ...expected, preview: !expected.preview }
      : { ...expected, compact: !expected.compact } };
    commitBlocks(current.map(item => item === block ? { ...block, runs } : item));
  }, [saving, book.readOnly, commitBlocks]);

  const isLinkCompact = useCallback((id: string, index: number, link: PreviewLink) =>
    previewOverrides[previewKey(id, index, link)] ?? isCompact(link), [previewOverrides]);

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
    const current = blocksRef.current;
    setCollapsed(previous => revealBlock(current, previous, current.findIndex(block => block.id === id)));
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

  type WidgetHint = { index: number; swap: boolean };
  const [widgetDrag, setWidgetDrag] = useState<{ mediaId: string; hint: WidgetHint | null } | null>(null);
  const widgetDragRef = useRef(widgetDrag);
  widgetDragRef.current = widgetDrag;
  const visibleRowsRef = useRef(visibleRows);
  visibleRowsRef.current = visibleRows;
  const dragBoxes = useRef<{ index: number; top: number; bottom: number; mediaId?: string }[]>([]);
  const refreshDragBoxes = useCallback(() => {
    const found: typeof dragBoxes.current = [];
    let pending = 0;
    for (const row of visibleRowsRef.current) {
      const node = rowRefs.current.get(row.block.id);
      if (!node) continue;
      pending += 1;
      const index = row.index;
      const mediaId = row.block.type === 'media' ? row.block.mediaId : undefined;
      node.measureInWindow((_x, y, _w, h) => {
        found.push({ index, top: y, bottom: y + Math.max(h, 1), mediaId });
        pending -= 1;
        if (pending === 0) dragBoxes.current = found;
      });
    }
  }, []);
  const onWidgetGesture = useCallback((mediaId: string, pageY: number, phase: 'start' | 'move' | 'end' | 'cancel') => {
    if (phase === 'cancel') {
      setWidgetDrag(null);
      return;
    }
    if (phase === 'start') {
      refreshDragBoxes();
      setWidgetDrag({ mediaId, hint: null });
      return;
    }
    if (phase === 'move') {
      refreshDragBoxes();
      const ordered = [...dragBoxes.current].sort((a, b) => a.top - b.top);
      const hit = ordered.find(box => pageY >= box.top && pageY < box.bottom);
      const hint: WidgetHint | null = hit && hit.mediaId !== mediaId
        ? { index: hit.index, swap: !!hit.mediaId }
        : !hit && ordered.length > 0 && pageY >= ordered[ordered.length - 1].bottom
          ? { index: blocksRef.current.length, swap: false }
          : null;
      const current = widgetDragRef.current;
      if (current?.mediaId === mediaId && current.hint?.index === hint?.index && current.hint?.swap === hint?.swap) return;
      setWidgetDrag({ mediaId, hint });
      const container = listContainerRef.current;
      container?.measureInWindow((_x, top, _w, height) => {
        if (pageY < top + 56) {
          scroll.current?.scrollToOffset({ offset: Math.max(0, scrollOffsetRef.current - 28), animated: false });
        } else if (pageY > top + height - 72) {
          scroll.current?.scrollToOffset({ offset: scrollOffsetRef.current + 28, animated: false });
        }
      });
      return;
    }
    const hint = widgetDragRef.current?.mediaId === mediaId ? widgetDragRef.current.hint : null;
    setWidgetDrag(null);
    if (!hint) return;
    const current = blocksRef.current;
    const target = current[hint.index];
    const next = hint.swap && target?.type === 'media'
      ? swapWidgets(current, mediaId, target.mediaId)
      : moveWidget(current, mediaId, hint.index);
    if (next !== current) commitBlocks(next);
  }, [commitBlocks, refreshDragBoxes]);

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
    const index = visibleRows.findIndex(row => row.index === targetLine);
    if (index >= 0) seekLine(index);
  }, [highlight, seekLine, targetLine, visibleRows]);

  useEffect(() => {
    if (highlight && !jumped.current) jumpToHit();
  }, [highlight, jumpToHit]);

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
      commitBlocks(replaceBlockWithSplit(currentBlocks, index, res.blocks));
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
    commitBlocks(replaceBlockWithSplit(currentBlocks, index, res.blocks));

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
      nextBlocks[index] = { ...block, kind: 'paragraph', checked: undefined, disclosure: undefined, level: undefined };
      commitBlocks(nextBlocks);
      return;
    }

    if ((block.depth ?? 0) > 0) {
      commitBlocks(shiftBlockDepth(currentBlocks, index, true));
      focusBlock(id, 0);
      return;
    }
    if (index === 0) return;
    if (hidden[index - 1]) {
      setCollapsed(previous => revealBlock(currentBlocks, previous, index - 1));
      return;
    }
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
  }, [language, commitBlocks, focusBlock, hidden]);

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

  const pickLink = (note: Note, line: number, preview: boolean) => {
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
    const link = { ...positionLink(local ? draft.id ?? '' : note.id, line, raw, label), preview };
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

  const applyBlockStyle = useCallback((kind: 'heading' | 'bullet' | 'task' | 'disclosure', level?: number) => {
    const target = getActiveTarget();
    const currentBlocks = blocksRef.current;
    const index = currentBlocks.findIndex(b => b.id === target.blockId);
    if (index === -1) return;
    const block = currentBlocks[index];
    if (block.type !== 'text') return;

    const nextBlocks = kind === 'disclosure'
      ? applyDisclosure(currentBlocks, index)
      : currentBlocks.map((item, itemIndex) => itemIndex === index ? toggleBlockKind(block, kind, level) : item);
    if (collapsed.has(block.id)) {
      setCollapsed(previous => {
        const next = new Set(previous);
        next.delete(block.id);
        return next;
      });
    }
    commitBlocks(nextBlocks);
    if (focusedBlockIdRef.current !== block.id) {
      focusBlock(block.id, target.selection.start, target.selection.end);
    } else {
      ensureBlockVisible(block.id, 60);
    }
  }, [getActiveTarget, commitBlocks, focusBlock, ensureBlockVisible, collapsed]);

  const changeIndent = useCallback((outdent: boolean) => {
    const target = getActiveTarget();
    const current = blocksRef.current;
    const next = shiftBlockDepth(current, current.findIndex(block => block.id === target.blockId), outdent);
    if (next === current) return;
    commitBlocks(next);
    focusBlock(target.blockId, target.selection.start, target.selection.end);
  }, [getActiveTarget, commitBlocks, focusBlock]);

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

  const editDateTag = useCallback((target: BlockTarget, tag: Tag) => {
    openTool({ type: 'date', target, tag });
  }, [openTool]);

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
    const parent = currentBlocks[index];
    const depth = (parent?.depth ?? 0) + (parent?.type === 'text' && parent.disclosure ? 1 : 0);
    const mediaBlock: MediaDocBlock = { id: newBlockId(), type: 'media', mediaId: media.id, depth };
    const nextBlocks = [...currentBlocks];
    nextBlocks.splice(insertAt, 0, mediaBlock);
    const next = nextBlocks[insertAt + 1];
    if (next?.type !== 'text' || (next.depth ?? 0) !== depth) {
      nextBlocks.splice(insertAt + 1, 0, { id: newBlockId(), type: 'text', kind: 'paragraph', depth, runs: [] });
    }
    commitBlocks(nextBlocks, [...latest.current.draft.media, media]);
    setCollapsed(previous => revealBlock(nextBlocks, previous, insertAt));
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

  const addStash = () => {
    const titles = new Set(latest.current.draft.media.filter(media => media.kind === 'stash').map(media => media.title));
    let title = 'Stash';
    for (let i = 2; titles.has(title); i++) title = `Stash ${i}`;
    insertMediaBlock({ id: randomUUID(), kind: 'stash', title, files: [], text: JSON.stringify({ items: [] }) }, getActiveTarget());
    endEdit();
  };

  const changeStash = useCallback((id: string, apply?: (stash: Stash) => Stash, title?: string) => {
    if (readOnly) return false;
    const current = latest.current.draft.media;
    const media = current.find(item => item.id === id && item.kind === 'stash');
    if (!media) return false;
    const updated = apply ? { ...media, text: JSON.stringify(apply(readStash(media))) }
      : { ...media, title: title ?? media.title };
    patch({ media: current.map(item => item === media ? updated : item) });
    return true;
  }, [patch, readOnly]);

  const addForm = () => {
    const id = randomUUID();
    insertMediaBlock({ id, kind: 'form', title: t('Formularz', 'Form'), files: [], text: JSON.stringify(newForm()) }, getActiveTarget());
    setFormEdit(id);
  };
  const addTable = () => {
    const table: Table = {
      columns: [{ id: randomUUID(), title: t('Nazwa', 'Name'), kind: 'text' }],
      rows: [{ id: randomUUID(), cells: {} }],
    };
    insertMediaBlock({ id: randomUUID(), kind: 'table', title: t('Tabela', 'Table'), files: [], text: JSON.stringify(table) }, getActiveTarget());
    endEdit();
  };

  const editRoutine = useCallback((id: string) => {
    endEdit();
    setRoutineEdit({ id });
  }, [endEdit]);

  const addRoutine = () => {
    const target = getActiveTarget();
    endEdit();
    setRoutineEdit({ target });
  };

  const updateRoutine = useCallback((id: string, routine: Routine) => {
    const current = latest.current.draft.media;
    if (readOnly || !current.some(media => media.id === id && media.kind === 'routine')) return false;
    patch({ media: current.map(media => media.id === id ? { ...media, title: routine.title, text: JSON.stringify(routine) } : media) });
    return true;
  }, [patch, readOnly]);

  const checkRoutine = useCallback((id: string, itemId: string, day: string, checked: boolean) => {
    const routine = readRoutine(latest.current.draft.media.find(media => media.id === id));
    if (!routine) return;
    const items = new Set(routine.checks[day] ?? []);
    if (checked) items.add(itemId);
    else items.delete(itemId);
    const checks = { ...routine.checks };
    if (items.size) checks[day] = [...items];
    else delete checks[day];
    updateRoutine(id, { ...routine, checks });
  }, [updateRoutine]);

  async function saveRoutine(title: string, items: RoutineItemEdit[]) {
    if (!routineEdit || readOnly) return false;
    const previous = 'id' in routineEdit
      ? readRoutine(latest.current.draft.media.find(media => media.id === routineEdit.id))
      : undefined;
    if ('id' in routineEdit && !previous) return false;
    const routine: Routine = await execute({ op: 'previewRoutine', routine: previous, title, items, day: today() });
    if ('id' in routineEdit) return updateRoutine(routineEdit.id, routine);
    insertMediaBlock({ id: randomUUID(), kind: 'routine', title: routine.title, files: [], text: JSON.stringify(routine) }, routineEdit.target);
    return true;
  }

  const editDeck = useCallback((id: string, edit: DeckEdit) => {
    endEdit();
    setDeckEdit({ id, edit });
  }, [endEdit]);

  const addDeck = () => {
    const deck: Deck = { tone: 'neutral', cards: [] };
    const id = randomUUID();
    insertMediaBlock({ id, kind: 'flashcards', title: '', files: [], text: JSON.stringify(deck) }, getActiveTarget());
    editDeck(id, { kind: 'card' });
  };

  const changeDeck = useCallback((id: string, ...[apply, title]: Parameters<DeckChange>) => {
    if (readOnly) return false;
    const current = latest.current.draft.media;
    const media = current.find(item => item.id === id && item.kind === 'flashcards');
    const previous = readDeck(media?.text);
    if (!media || !previous) return false;
    const text = JSON.stringify(apply(previous));
    if (!readDeck(text) || (title !== undefined && !validDeckTitle(title))) {
      Alert.alert(t('Nie udało się zapisać fiszek', 'Could not save the flashcards'),
        t('Sprawdź długość tekstu i liczbę fiszek.', 'Check the text length and number of cards.'));
      return false;
    }
    if (text !== media.text || (title !== undefined && title !== media.title)) {
      patch({ media: current.map(item => item.id === id ? { ...item, title: title ?? item.title, text } : item) });
    }
    return true;
  }, [patch, readOnly, t]);

  const editTable = useCallback((id: string, edit: TableEdit) => {
    endEdit();
    setTableEdit({ id, edit });
  }, [endEdit]);

  const changeTable = useCallback((id: string, apply: (table: Table) => Table, title?: string) => {
    if (readOnly) return false;
    const current = latest.current.draft.media;
    const media = current.find(item => item.id === id && item.kind === 'table');
    const previous = readTable(media?.text);
    if (!media || !previous) return false;
    const next = apply(previous);
    const text = JSON.stringify(next);
    if (!validTable(next) || Buffer.byteLength(text, 'utf8') > maxTableBytes) {
      Alert.alert(t('Nie udało się zmienić tabeli', 'Could not update the table'),
        t('Sprawdź długość wartości i rozmiar tabeli.', 'Check the value length and table size.'));
      return false;
    }
    if (text !== media.text || (title !== undefined && title !== media.title)) {
      patch({ media: current.map(item => item.id === id ? { ...item, title: title ?? item.title, text } : item) });
    }
    return true;
  }, [patch, readOnly, t]);

  const editForm = useCallback((id: string) => {
    endEdit();
    setFormEdit(id);
  }, [endEdit]);
  const openTable = useCallback((id: string) => {
    endEdit();
    setFullTable(id);
  }, [endEdit]);
  const pickTableDate = useCallback((date: TableDate) => {
    endEdit();
    setTableDate(date);
  }, [endEdit]);
  const submitResponse: SubmitResponse = useCallback(async (source, form, row) => {
    if (readOnly || form.table !== source.media.id) return false;
    const sent = latest.current;
    const { draft, original } = sent;
    const savedLocal = source.local && original && draft.media === original.media && draft.body === original.body
      && draft.title === original.title && draft.emoji === original.emoji && !writing.current;
    if (source.local && !savedLocal) {
      let added = false;
      const updated = changeTable(source.media.id, table => {
        if (responseError(table, form, row)) return table;
        added = true;
        return { ...table, rows: [...table.rows, row] };
      });
      return updated && added ? 'draft' : false;
    }
    if (!source.noteId) return false;
    if (savedLocal) setSaving(true);
    try {
      const result = await mutate({ op: 'submitTableForm', bookId: draft.bookId, sourceNoteId: original?.id,
        targetNoteId: source.noteId, form, row }, true);
      if (savedLocal && result) {
        const updated = result.notes.find(note => note.id === source.noteId);
        if (updated) acknowledge(sent, updated);
      }
      return result ? 'saved' : false;
    } finally {
      if (savedLocal) setSaving(false);
    }
  }, [readOnly, changeTable, mutate, acknowledge]);
  const saveForm = (title: string, form: TableForm) => {
    if (readOnly || !formEdit) return;
    patch({ media: latest.current.draft.media.map(media => media.id === formEdit
      ? { ...media, title, text: JSON.stringify(form) } : media) });
    setFormEdit(undefined);
  };

  const updateBoard = useCallback((apply: (board: Board) => Board, attached?: Media) => {
    const current = latest.current.draft.media;
    const media = current.find(item => item.id === boardId);
    if (!media || readOnly) return;
    const previous = readBoard(media);
    const board = apply(previous);
    const kept = canvasIds(board);
    const removed = canvasIds(previous);
    if (!canEditCanvas && [...removed].some(id => !kept.has(id))) return;
    const next = current.filter(item => (!removed.has(item.id) || kept.has(item.id)) && item.id !== attached?.id)
      .map(item => item.id === boardId ? { ...item, text: JSON.stringify(board) } : item);
    patch({ media: attached ? [...next, attached] : next });
  }, [boardId, patch, readOnly]);

  const openCanvas = useCallback((media?: Media, card?: string) => {
    const scene = canEditCanvas && !readOnly ? editableScene(media) : undefined;
    if (scene) openTool({ type: 'canvas', target: !card && !media ? getActiveTarget() : undefined, card, media, scene });
    else if (media) showStory(media, 0);
  }, [readOnly, openTool, showStory, getActiveTarget]);

  const saveCanvas = (media: Media) => {
    if (tool?.type !== 'canvas' || readOnly || saving || !canEditCanvas) return false;
    const total = otherBytes + mediaBytes(latest.current.draft.media.filter(item => item.id !== media.id)) + mediaBytes([media]);
    if (total > maxBytes) {
      Alert.alert(t('Brak miejsca na canvas', 'Canvas storage limit reached'));
      return false;
    }
    const cardId = tool.card;
    const board = cardId ? latest.current.draft.media.find(item => item.id === boardId) : undefined;
    if (cardId && (!board || !readBoard(board).columns.some(column =>
      column.cards.some(card => card.id === cardId)))) return false;
    if (tool.media && !latest.current.draft.media.some(item => item.id === tool.media?.id)) return false;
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
    if (!canEditCanvas && attached.size) return;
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

  const handleConvertAudioToText = useCallback((media: Media, plain = false) => {
    if (readOnly || saving) return;
    const currentMedia = latest.current.draft.media;
    const audio = currentMedia.find(m => m.id === media.id && m.kind === 'audio');
    if (!audio?.transcript?.trim()) return;
    if (plain) {
      const paragraphs = transcriptParagraphs(audio.transcript);
      if (!paragraphs.length) return;
      const asBlocks = (depth?: number, firstId?: string) =>
        paragraphs.map((line, index) =>
          parseBlockLine('\t'.repeat(depth ?? 0) + line, index === 0 ? firstId : undefined));
      const currentBlocks = blocksRef.current;
      const isRecording = (block: RichBlock): block is MediaDocBlock =>
        block.type === 'media' && block.mediaId === audio.id;
      const nextBlocks = currentBlocks.some(isRecording)
        ? currentBlocks.flatMap(block => isRecording(block) ? asBlocks(block.depth, block.id) : [block])
        : [...currentBlocks, ...asBlocks()];
      commitBlocks(nextBlocks, currentMedia.filter(m => m.id !== audio.id));
      return;
    }
    const converted: Media = {
      id: audio.id,
      kind: 'transcript',
      title: audio.title,
      transcript: audio.transcript,
      durationSecs: audio.durationSecs,
      recordedAt: audio.recordedAt,
      files: [],
    };
    patch({ media: currentMedia.map(m => m.id === audio.id ? converted : m) });
  }, [readOnly, saving, commitBlocks, patch]);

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
      insertMediaBlock(pdfMedia, target);
    } catch {
      Alert.alert(
        'PDF',
        t(
          'Nie udało się dodać pliku PDF. Sprawdź format i limit 24 MiB na notatnik.',
          'Could not attach PDF. Check format and the 24 MiB notebook limit.',
        ),
      );
    }
  }, [getActiveTarget, available, insertMediaBlock, t]);

  const removeMedia = useCallback((media: Media) => {
    const title = media.kind === 'routine' ? t('Usunąć rutynę wraz z historią?', 'Delete routine and its history?')
      : media.kind === 'flashcards' ? t('Usunąć zestaw fiszek?', 'Delete flashcard deck?')
      : media.kind === 'form' ? t('Usunąć formularz?', 'Delete form?')
      : media.kind === 'table' ? t('Usunąć tabelę?', 'Delete table?')
      : media.kind === 'stash' ? t('Usunąć Stash wraz z szybkimi notatkami?', 'Delete Stash and its quick notes?')
      : t('Usunąć załącznik?', 'Delete attachment?');
    Alert.alert(title, media.title || undefined, [
      { text: t('Anuluj', 'Cancel'), style: 'cancel' },
      {
        text: t('Usuń', 'Delete'),
        style: 'destructive',
        onPress: () => {
          endEdit();
          const nextBlocks = blocksRef.current.filter(
            b => !(b.type === 'media' && b.mediaId === media.id),
          );
          const current = latest.current.draft.media;
          const removed = new Set(stashAttachmentIds(current.find(item => item.id === media.id) ?? media));
          for (const block of nextBlocks) {
            if (block.type === 'media') removed.delete(block.mediaId);
          }
          const retained = current.filter(item => item.id !== media.id);
          if (removed.size) {
            for (const id of retained.flatMap(stashAttachmentIds)) removed.delete(id);
          }
          commitBlocks(nextBlocks, retained.filter(item => !removed.has(item.id)));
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

  const jumpToLine = useCallback((line: number) => {
    const current = blocksRef.current;
    setCollapsed(previous => revealBlock(current, previous, line));
    setHighlight(line + 1);
    jumped.current = false;
    stopSeeking();
    const index = visibleRows.findIndex(row => row.index === line);
    if (index >= 0) requestAnimationFrame(() => { if (!jumped.current) seekLine(index); });
  }, [seekLine, stopSeeking, visibleRows]);

  const followLink = useCallback((link: NoteLink) => {
    if ('kind' in link && (link.kind === 'web' || link.kind === 'feed')) {
      void Linking.openURL(link.url).catch(() => Alert.alert(t('Nie można otworzyć linku', 'Could not open link')));
      return;
    }
    const { draft } = latest.current;
    const local = !link.noteId || link.noteId === draft.id;
    const note = local ? draft : notesById.get(link.noteId);
    const targetLine = 'heading' in link
      ? resolveHeading(link, draft, notes, language)?.line
      : note && resolvePosition(link, note.body) - 1;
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
    if (targetLine === -1) {
      stopSeeking();
      setHighlight(0);
      scroll.current?.scrollToOffset({ offset: 0, animated: true });
    } else {
      jumpToLine(targetLine);
    }
  }, [notes, notesById, language, t, done, endEdit, jumpToLine, stopSeeking]);

  useBack(() => {
    if (voiceCapture.active) voiceCapture.cancel();
    else if (linkTarget) closeLinkSearch();
    else if (tool) closeTool();
    else if (routineEdit) setRoutineEdit(undefined);
    else if (deckEdit) setDeckEdit(undefined);
    else if (tableEdit) setTableEdit(undefined);
    else if (tableDate) setTableDate(undefined);
    else if (formEdit) setFormEdit(undefined);
    else if (fullTable) setFullTable(undefined);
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

  const activeVariableIndex = blockIndices.get(focusedBlockId ?? '') ?? -1;
  const activeVariableBlock = blocks[activeVariableIndex];
  const variableProjection = useMemo(() => activeVariableBlock?.type === 'text'
    ? projectBlock(activeVariableBlock.runs, language) : undefined, [activeVariableBlock, language]);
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

  const editQuery = useCallback((target: BlockTarget, query: TableQuery) => openTool({ type: 'query', target, query }), [openTool]);
  const applyQuery = (query: TableQuery) => {
    if (tool?.type !== 'query' || readOnly) return;
    const { blockId, selection } = tool.target;
    const block = blocksRef.current.find(b => b.id === blockId);
    if (block?.type !== 'text') return;
    const [left] = splitRunsAt(block.runs, selection.start, language);
    const [, right] = splitRunsAt(block.runs, selection.end, language);
    const runs = normalizeRuns([...left, { type: 'query', query }, ...right]);
    commitBlocks(blocksRef.current.map(b => b === block ? { ...block, runs } : b));
    bumpSyncGen(blockId);
    closeTool();
    endEdit();
  };

  const editFormula = useCallback((target: BlockTarget, source: string) => openTool({ type: 'formula', target, source }), [openTool]);
  const applyFormula = (source: string) => {
    if (tool?.type !== 'formula' || readOnly) return;
    const { blockId, selection } = tool.target;
    const block = blocksRef.current.find(b => b.id === blockId);
    if (block?.type !== 'text') return;
    if (tool.source !== undefined && !projectBlock(block.runs, language).spans.some(span =>
      span.type === 'formula' && span.start === selection.start && span.end === selection.end && span.text === tool.source)) return;
    const [left] = splitRunsAt(block.runs, selection.start, language);
    const [, right] = splitRunsAt(block.runs, selection.end, language);
    const runs = normalizeRuns([...left, { type: 'formula', text: source }, ...right]);
    commitBlocks(blocksRef.current.map(b => b === block ? { ...block, runs } : b));
    bumpSyncGen(blockId);
    closeTool();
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
  const routineMedia = routineEdit && 'id' in routineEdit ? mediaById.get(routineEdit.id) : undefined;
  const deckMedia = deckEdit ? mediaById.get(deckEdit.id) : undefined;
  useEffect(() => {
    if (deckEdit && (!deckMedia || readOnly)) setDeckEdit(undefined);
  }, [readOnly, deckEdit, deckMedia]);
  const fullTableMedia = fullTable ? mediaById.get(fullTable) : undefined;
  const formMedia = formEdit ? mediaById.get(formEdit) : undefined;
  const tableMedia = tableEdit ? mediaById.get(tableEdit.id) : undefined;
  useEffect(() => {
    if (tableEdit && (!tableMedia || readOnly)) setTableEdit(undefined);
  }, [readOnly, tableEdit, tableMedia]);
  const boardChoices = useCallback((note: string, heading: string) =>
    headingChoices(draft, notes, note, heading, -1, t('Bez tytułu', 'Untitled'), language),
  [draft, notes, t, language]);

  const probeSkipRef = useRef<Set<string> | null>(null);
  const probedRef = useRef(new Set<string>());
  const probingRef = useRef(new Set<string>());
  const probeActive = useRef(false);
  const canUpgradeLinks = useRef(false);
  canUpgradeLinks.current = !readOnly && !saving;
  useEffect(() => {
    probeActive.current = true;
    return () => { probeActive.current = false; };
  }, []);
  useEffect(() => {
    if (probeSkipRef.current === null) {
      const skip = new Set<string>();
      for (const block of blocksRef.current) {
        if (block.type !== 'text') continue;
        for (const run of block.runs) {
          if (run.type === 'link' && 'kind' in run.link && run.link.kind === 'web') skip.add(run.link.url);
        }
      }
      probeSkipRef.current = skip;
      return;
    }
    if (readOnly || saving) return;
    const skip = probeSkipRef.current;
    for (const block of blocks) {
      if (block.type !== 'text') continue;
      block.runs.forEach(run => {
        if (run.type !== 'link' || !('kind' in run.link) || run.link.kind !== 'web') return;
        const link = run.link;
        if (socialPreviewSource(link) || probingRef.current.has(link.url) || probedRef.current.has(link.url) || skip.has(link.url)) return;
        probingRef.current.add(link.url);
        void probeFeedUrl(link.url, !!original?.hidden).then(canonical => {
          probingRef.current.delete(link.url);
          probedRef.current.add(link.url);
          if (!probeActive.current || !canUpgradeLinks.current || !canonical) return;
          const replacement = feedLink(canonical);
          if (!replacement) return;
          const current = blocksRef.current;
          let changed = false;
          const next = current.map(item => {
            if (item.type !== 'text') return item;
            let replaced = false;
            const runs = item.runs.map(run => {
              if (run.type !== 'link' || !('kind' in run.link) || run.link.kind !== 'web' || run.link.url !== link.url) return run;
              replaced = true;
              return { ...run, link: { ...replacement, compact: run.link.compact } };
            });
            changed ||= replaced;
            return replaced ? { ...item, runs } : item;
          });
          if (changed) commitBlocks(next);
        });
      });
    }
  }, [blocks, readOnly, saving, original?.id, original?.hidden, commitBlocks]);

  useEffect(() => {
    if (!original?.hidden) return;
    return () => clearPrivateFeedMemory();
  }, [original?.hidden]);

  const openFeedReader = useCallback((feed: Feed, item: FeedItem) => {
    Keyboard.dismiss();
    setReader({ kind: 'feed', feed, item });
  }, []);

  const openWebReader = useCallback((url: string, article: Article, error?: string) => {
    Keyboard.dismiss();
    setReader({ kind: 'web', url, article, error });
  }, []);

  const firstTextIndex = useMemo(() => blocks.findIndex(b => b.type === 'text'), [blocks]);
  const hasHeadings = useMemo(() => blocks.some(block => headingLevel(block) !== undefined), [blocks]);
  const outline = useMemo(() => {
    const entries: { id: string; index: number; depth: number; text: string }[] = [];
    if (!contentsOpen) return entries;
    const levels: number[] = [];
    blocks.forEach((block, index) => {
      if (block.type !== 'text') return;
      const level = headingLevel(block);
      if (level === undefined) return;
      while (levels.length && levels[levels.length - 1] >= level) levels.pop();
      const depth = levels.length;
      levels.push(level);
      const text = projectBlock(block.runs, language).text.trim();
      entries.push({ id: block.id, index, depth, text: text || t('Nagłówek', 'Heading') });
    });
    return entries;
  }, [blocks, contentsOpen, language, t]);

  const toggleDisclosure = (id: string) => {
    const next = new Set(collapsed);
    if (next.has(id)) next.delete(id);
    else {
      next.add(id);
      const focus = blocks.findIndex(block => block.id === focusedBlockIdRef.current);
      if (hiddenBlocks(blocks, next)[focus] === id) endEdit();
    }
    setCollapsed(next);
  };
  const isOnlyEmpty = blocks.length === 1 && blocks[0].type === 'text' && blocks[0].runs.length === 0 && blocks[0].kind === 'paragraph';

  const highlightedDateOffset = useMemo(() => {
    if (!highlight || highlight <= 0 || session.column === undefined) return undefined;
    const rawLine = draft.body.split('\n')[highlight - 1];
    if (!rawLine) return undefined;
    return mapRawColumnToVisible(rawLine, session.column, language);
  }, [highlight, session.column, draft.body, language]);

  const insertMenu = insertOpen ? (<View style={{ position: 'absolute', right: editing ? 14 : undefined, left: editing ? undefined : pageInset, bottom: editing ? 2 : 65, maxHeight: editing ? '98%' : '84%', width: 180, padding: 5,
          borderRadius: 16, backgroundColor: c.sheet, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line,
          elevation: 8, shadowColor: '#000', shadowOpacity: 0.12, shadowRadius: 14, shadowOffset: { width: 0, height: 5 } }}>
          <ScrollView keyboardShouldPersistTaps="always">
          {([
            ['code-slash-outline', t('Zmienna', 'Variable'), chooseVariable],
            ['images-outline', t('Zdjęcia', 'Photos'), () => openTool({ type: 'album', target: getActiveTarget() })],
            ['calendar-clear-outline', t('Data', 'Date'), chooseDate],
            ['pencil-outline', 'Canvas', openCanvas],
            ['grid-outline', 'Kanban', addBoard],
            ['file-tray-outline', 'Stash', addStash],
            ['list-outline', t('Tabela', 'Table'), addTable],
            ['calculator-outline', t('Wzór', 'Formula'), () => openTool({ type: 'formula', target: getActiveTarget() })],
            ['calculator-outline', t('Dane z tabeli', 'Table data'), () => openTool({ type: 'query', target: getActiveTarget() })],
            ['clipboard-outline', t('Formularz', 'Form'), addForm],
            ['layers-outline', t('Fiszki', 'Flashcards'), addDeck],
            ['checkbox-outline', t('Rutyna', 'Routine'), addRoutine],
            ['document-text-outline', 'PDF', () => void attachPdf()],
          ] as [IconName, string, () => void][]).filter(([, , action]) => canEditCanvas || action !== openCanvas).map(([icon, label, action]) =>
            <Pressable key={label} accessibilityRole="button" onPress={() => { setInsertOpen(false); action(); }}
              style={({ pressed }) => [styles.row, { minHeight: 44, paddingHorizontal: 10, gap: 8, borderRadius: 10,
                backgroundColor: pressed ? c.wash : action === chooseVariable ? c.tint : undefined }]}>
              {action === chooseVariable
                ? <MaterialCommunityIcons accessible={false} name="brain" size={18} color={c.accent} />
                : <Icon name={icon} size={18} color={c.dim} />}
              <Txt style={{ fontSize: 14, fontWeight: '600', color: action === chooseVariable ? c.accent : c.ink }}>{label}</Txt>
            </Pressable>)}
          </ScrollView>
        </View>) : null;

  return (
    <>
    <Layer keyboard={!tool && !tableEdit && !fullTable && !formEdit && !deckEdit && !routineEdit} tabletMaxWidth={900}>
      <View style={styles.top}>
        <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={() => void done()}
          disabled={saving} size={20} color={c.dim} />
        {original?.hidden && <PrivacyBadge />}
        <Txt muted numberOfLines={1} style={[styles.grow, styles.small]}>
          {book.name}
        </Txt>
        {dirty && !book.readOnly && (
          <Action label={t('Odrzuć zmiany', 'Discard changes')} icon="arrow-undo-outline" disabled={saving} onPress={discard} />
        )}
        <Button label={saving ? t('Zapisuję…', 'Saving…') : t('Gotowe', 'Done')} onPress={() => void done()} disabled={saving} />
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
          data={visibleRows}
          keyExtractor={item => item.block.id}
          initialNumToRender={16}
          maxToRenderPerBatch={10}
          windowSize={9}
          removeClippedSubviews={false}
          extraData={widgetDrag}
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
          ListHeaderComponent={<>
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
                autoFocus={!original && !book.readOnly}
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
            {hasHeadings && (
              <View style={{ marginTop: -8, marginBottom: 12 }}>
                <Pressable accessibilityRole="button" accessibilityState={{ expanded: contentsOpen }}
                  onPress={() => setContentsOpen(open => !open)}
                  style={({ pressed }) => [styles.row, { alignSelf: 'flex-start', minHeight: 34, gap: 5,
                    paddingHorizontal: 5, opacity: pressed ? 0.55 : 1 }]}>
                  <Icon name={contentsOpen ? 'chevron-down' : 'chevron-forward'} size={12} color={c.dim} />
                  <Txt muted style={{ fontSize: 12, fontWeight: '600' }}>{t('Spis treści', 'Contents')}</Txt>
                </Pressable>
                {contentsOpen && <ScrollView nestedScrollEnabled keyboardShouldPersistTaps="handled"
                  style={{ maxHeight: 216, marginLeft: 10, borderLeftWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
                  {outline.map(item => (
                    <Pressable key={item.id} accessibilityRole="button" onPress={() => {
                      endEdit();
                      jumpToLine(item.index);
                    }} style={({ pressed }) => ({ paddingLeft: 10 + item.depth * 14, paddingRight: 8,
                      minHeight: 30, justifyContent: 'center', opacity: pressed ? 0.55 : 1 })}>
                      <Txt numberOfLines={1} muted={item.depth > 0}
                        style={{ fontSize: 13, fontWeight: item.depth === 0 ? '600' : '400' }}>{item.text}</Txt>
                    </Pressable>
                  ))}
                </ScrollView>}
              </View>
            )}
          </>
          }
          renderItem={({ item: { block: item, index } }) => {
            const media = item.type === 'media' ? mediaById.get(item.mediaId) : undefined;
            const isHighlighted = highlight === index + 1;
            const previews = item.type === 'text' ? item.runs.flatMap((run, runIndex) => {
              if (run.type !== 'link' || !('kind' in run.link)) return [];
              const link = run.link;
              if (link.kind === 'position') {
                if (isLinkCompact(item.id, runIndex, link)) return [];
                const local = !link.noteId || link.noteId === draft.id;
                const linked = notesById.get(link.noteId);
                const target = local ? draft : linked && (!linked.hidden || original?.hidden) ? linked : undefined;
                return [<NotePreviewCard key={`${runIndex}:note:${link.noteId}`} link={link} target={target}
                  open={() => followLink(link)}
                  collapse={!saving ? () => toggleLinkPreview(item.id, runIndex, link) : undefined} />];
              }
              if (link.kind === 'web') {
                const source = socialPreviewSource(link);
                if (!source && !validatePublicUrl(link.url)) return [];
                const privateNote = !!original?.hidden;
                const key = `${runIndex}:${source?.endpoint ?? link.url}:${privateNote}`;
                if (!isLinkCompact(item.id, runIndex, link)) {
                  const collapse = !saving ? () => toggleLinkPreview(item.id, runIndex, link) : undefined;
                  return source
                    ? [<SocialPreview key={key} link={link} source={source} open={() => followLink(link)} collapse={collapse} />]
                    : [<WebPreview key={key} link={link} privateNote={privateNote} open={() => followLink(link)}
                        read={(article, error) => openWebReader(link.url, article, error)} collapse={collapse} />];
                }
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
              }
              if (link.kind === 'feed') {
                const key = `${runIndex}:feed:${link.url}`;
                if (!isLinkCompact(item.id, runIndex, link)) return [<FeedWidget key={key} link={link}
                  privateNote={!!original?.hidden}
                  open={openFeedReader}
                  collapse={!saving ? () => toggleLinkPreview(item.id, runIndex, link) : undefined} />];
                if (focusedBlockId !== item.id || readOnly) return [];
                return [<Pressable key={key} accessibilityRole="button"
                  accessibilityLabel={t('Rozwiń kanał', 'Expand feed')}
                  onPress={() => toggleLinkPreview(item.id, runIndex, link)}
                  onLongPress={() => followLink(link)}
                  style={[styles.row, { alignSelf: 'flex-start', marginTop: 3, borderRadius: 8, minHeight: 28,
                    paddingHorizontal: 8, gap: 5, backgroundColor: c.tint }]}>
                  <Icon name="expand-outline" size={13} color={c.accent} />
                  <Txt style={{ fontSize: 12, color: c.accent }}>{linkLabel(link)}</Txt>
                </Pressable>];
              }
              return [];
            }) : [];
            const disclosure = item.type === 'text' && item.disclosure;
            const closed = collapsed.has(item.id);
            const depth = item.depth ?? 0;
            const parentIndex = parents[index];
            const parentDepth = parentIndex === undefined ? undefined : blocks[parentIndex]?.depth ?? 0;
            const shown = Math.min(depth, 7) * 22;
            const lead = parentDepth === undefined ? shown : Math.min(parentDepth, 7) * 22 + 8;
            const gutter = parentDepth === undefined ? 0 : Math.max(0, shown - lead);
            const drop = widgetDrag?.hint?.index === index ? widgetDrag.hint : undefined;
            return (
              <View style={[styles.row, {
                alignItems: 'flex-start',
                marginLeft: lead,
                paddingLeft: gutter,
                borderLeftWidth: parentDepth === undefined ? 0 : 2,
                borderLeftColor: c.line,
                borderTopWidth: drop && !drop.swap ? 2 : 0,
                borderTopColor: c.accent,
                backgroundColor: drop?.swap ? c.tint : undefined,
                borderRadius: drop?.swap ? 12 : 0,
              }]}>
                {disclosure && <Pressable accessibilityRole="button" accessibilityState={{ expanded: !closed }}
                  accessibilityLabel={closed ? t('Rozwiń blok', 'Expand block') : t('Zwiń blok', 'Collapse block')}
                  onPress={() => toggleDisclosure(item.id)}
                  hitSlop={6} style={[styles.center, { width: 22, height: 28,
                    marginTop: headingLevel(item) !== undefined && index > 0 ? 12 : 1 }]}>
                  <Icon name={closed ? 'chevron-forward' : 'chevron-down'} size={14} color={c.dim} />
                </Pressable>}
                <View style={styles.grow}>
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
                    onRowLayout={highlight && targetLine === index && !jumped.current ? () => {
                      jumpToHit();
                      jumped.current = true;
                    } : undefined}
                    onOpenDate={readOnly ? undefined : editDateTag}
                    onEditAlbum={handleEditAlbum}
                    onBoard={openBoard}
                    onEditDeck={editDeck}
                    onEditRoutine={editRoutine}
                    onCheckRoutine={checkRoutine}
                    onOpenTable={openTable}
                    onEditForm={editForm}
                    formSources={media?.kind === 'form' || (item.type === 'text' && item.runs.some(r => r.type === 'query')) ? formSources : undefined}
                    onFormula={readOnly ? undefined : editFormula}
                    onQuery={readOnly ? undefined : editQuery}
                    submitResponse={media?.kind === 'form' ? submitResponse : undefined}
                    onEditTable={editTable}
                    onPickTableDate={pickTableDate}
                    onChangeTable={changeTable}
                    onChangeStash={changeStash}
                    stashAttachments={media?.kind === 'stash' ? draft.media : undefined}
                    onCanvas={openCanvas}
                    onRemoveMedia={removeMedia}
                    onConvertAudioToText={handleConvertAudioToText}
                    onSetAudioPolicy={handleSetAudioPolicy}
                    onWidgetGesture={readOnly ? undefined : onWidgetGesture}
                  />
                  {previews.length > 0 && <View style={{ marginLeft: item.type === 'text' &&
                    (item.kind === 'task' || (item.kind === 'bullet' && !item.disclosure)) ? 28 : 0 }}>
                    {previews}
                  </View>}
                </View>
              </View>
            );
          }}
          ListFooterComponent={
            !readOnly ? (
              <Pressable
                style={{
                  minHeight: 160,
                  borderTopWidth: widgetDrag?.hint?.index === blocks.length ? 2 : 0,
                  borderTopColor: c.accent,
                }}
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
              active={activeBlock?.kind === 'bullet' && !activeBlock.disclosure}
              icon="list"
              label={t('Lista', 'Bullets')}
              onPress={() => applyBlockStyle('bullet')}
            />
            <ToolbarToggle
              active={activeBlock?.kind === 'heading' && !activeBlock.disclosure && (activeBlock.level ?? 2) === 2}
              label={t('Nagłówek 2', 'Heading 2')}
              glyph="H2"
              onPress={() => applyBlockStyle('heading', 2)}
            />
            <ToolbarToggle
              active={activeBlock?.kind === 'heading' && !activeBlock.disclosure && activeBlock.level === 3}
              label={t('Nagłówek 3', 'Heading 3')}
              glyph="H3"
              onPress={() => applyBlockStyle('heading', 3)}
            />
            <ToolbarToggle active={!!activeBlock?.disclosure} icon="chevron-forward"
              label={t('Zmień typ na zwijany lub zwykły', 'Convert between toggle and regular block')}
              onPress={() => applyBlockStyle('disclosure')} />
            <ToolbarToggle active={false} icon="arrow-forward-outline"
              label={t('Zwiększ wcięcie', 'Indent block')} onPress={() => changeIndent(false)} />
            <ToolbarToggle active={false} icon="arrow-back-outline"
              label={t('Zmniejsz wcięcie', 'Outdent block')} onPress={() => changeIndent(true)} />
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
          {activeDateSpan && <ToolbarToggle active icon="calendar-clear-outline" label={t('Edytuj datę', 'Edit date')} onPress={chooseDate} />}
          <ToolbarToggle active={insertOpen} icon="add" label={t('Wstaw', 'Insert')}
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
          <Button icon="mic-outline" label={t('Nagraj', 'Record')}
            style={{ paddingHorizontal: 15, borderRadius: 22 }} onPress={voiceCapture.startVoice} />
        </View>}

      {!book.readOnly && voiceCapture.overlay}

      {book.readOnly && <Txt muted style={{ textAlign: 'center', padding: 12 }}>{t('Tylko odczyt', 'Read only')}</Txt>}
      {linkTarget && <Search data={{ books: [book], notes }} book={book}
        destinations={{ draft, pick: pickLink }} close={closeLinkSearch} />}
      {tool?.type === 'formula' && <FormulaSheet initial={tool.source} apply={applyFormula} close={closeTool} />}
      {tool?.type === 'query' && <QueryPicker sources={formSources} initial={tool.query} apply={applyQuery} close={closeTool} />}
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
      {routineEdit && !readOnly && <RoutineForm routine={readRoutine(routineMedia)} save={saveRoutine}
        close={() => setRoutineEdit(undefined)} />}
      {deckEdit && deckMedia && !readOnly && <FlashcardEditor
        key={`${deckEdit.id}:${deckEdit.edit.kind}:${deckEdit.edit.card ?? ''}`}
        media={deckMedia} edit={deckEdit.edit} update={(apply, title) => changeDeck(deckEdit.id, apply, title)}
        choose={edit => setDeckEdit({ id: deckEdit.id, edit })} close={() => setDeckEdit(undefined)}
        remove={() => removeMedia(deckMedia)} />}
      {fullTableMedia && <Layer keyboard={!tableEdit}>
        <View style={[styles.grow, { paddingHorizontal: 12, paddingBottom: 16, gap: 8 }]}>
          <View style={[styles.row, { minHeight: 52 }]}>
            <Action icon="chevron-back" label={t('Wróć do notatki', 'Back to note')} onPress={() => setFullTable(undefined)} />
            <Txt style={styles.heading}>{t('Tabela', 'Table')}</Txt>
          </View>
          <NoteTable key={fullTableMedia.id} media={fullTableMedia} expanded
            edit={readOnly ? undefined : edit => editTable(fullTableMedia.id, edit)}
            pickDate={pickTableDate}
            update={readOnly ? undefined : (apply, title) => changeTable(fullTableMedia.id, apply, title)} />
        </View>
      </Layer>}
      {formMedia && readForm(formMedia) && !readOnly && <FormEditor media={formMedia} sources={formSources}
        close={() => setFormEdit(undefined)} save={saveForm} remove={() => { setFormEdit(undefined); removeMedia(formMedia); }} />}
      {tableEdit && tableMedia && !readOnly && <TableEditor key={tableEdit.id} media={tableMedia} edit={tableEdit.edit}
        update={(apply, title) => changeTable(tableEdit.id, apply, title)} close={() => setTableEdit(undefined)} />}
      {tableDate && !readOnly && <DateSheet title={tableDate.title} recurrence={false}
        value={tableDate.value ? { date: tableDate.value } : undefined}
        close={() => setTableDate(undefined)} apply={tag => {
          if (tableDate.choose(tag?.date ?? '')) setTableDate(undefined);
        }} />}
      {boardMedia && <Kanban board={readBoard(boardMedia)} title={draft.title} media={draft.media} readOnly={readOnly}
        close={() => setBoardId(undefined)} update={updateBoard} choices={boardChoices} openHeading={followLink}
        openCanvas={(card, media) => openCanvas(media, card)} remove={removeBoard} />}
      {tool?.type === 'canvas' && !readOnly && canEditCanvas && <Canvas
        key={tool.media?.id ?? tool.card ?? 'new'} media={tool.media}
        scene={tool.scene} close={closeTool} save={saveCanvas} limit={available + (tool.media ? mediaBytes([tool.media]) : 0)}
        pdfs={draft.media.filter(item => item.kind === 'pdf')} remove={tool.media ? () => {
          const id = tool.media!.id;
          if (tool.card) updateBoard(board => ({ columns: board.columns.map(column => ({ ...column,
            cards: column.cards.map(card => card.id === tool.card ? { ...card, canvasId: undefined } : card),
          })) }));
          else commitBlocks(blocksRef.current.filter(block => block.type !== 'media' || block.mediaId !== id),
            latest.current.draft.media.filter(item => item.id !== id));
          closeTool();
        } : undefined} />}
      {reader && <FeedReader key={reader.kind === 'web' ? reader.url : `${reader.feed.title}:${reader.item.id}`} source={reader}
        privateNote={!!original?.hidden} close={() => setReader(undefined)} />}
    </>
  );
}

function ToolbarToggle({
  icon,
  glyph,
  label,
  active,
  onPress,
}: {
  icon?: IconName;
  glyph?: string;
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
      {icon ? <Icon name={icon} color={active ? c.accent : c.ink} size={20} />
        : <Txt style={{ fontSize: 14, fontWeight: '600', color: active ? c.accent : c.ink }}>{glyph}</Txt>}
    </Pressable>
  );
}
