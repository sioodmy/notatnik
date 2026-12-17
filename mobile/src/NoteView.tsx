import { InlineFormula } from './InlineFormula';
import { tableSources, type TableSource } from './formData';
import { querySizes, type TableQuery } from './tableQuery';
import { faviconUrl, linkLabel, resolvePosition, validatePublicUrl, type FeedLink, type NoteLink, type PositionLink, type WebLink } from './noteLinks';
import { LinearGradient } from 'expo-linear-gradient';
import { memo, useMemo, useState } from 'react';
import { Image, Pressable, StyleSheet, Text, useWindowDimensions, View, type GestureResponderEvent } from 'react-native';
import { formatDate, today, type Tag } from './dates';
import { MediaBlock, type ShowStory } from './Media';
import type { AudioPolicy, Book, Draft, Media, Note } from './model';
import { parseBlockLine, projectBlock, resolveQueries, withoutLinkLabels } from './richText';
import { mediaPattern, snippet, type Range } from './text';
import { extractTimesForDateRanges, splitTextByTimeMatches } from './timeNlp';
import { InlineVariable, variableChipArrow, variableChipContent, variableChipExtraWidth, variableChipHeight, variableChipOperation, variableChipText, variableChipValue } from './VariableView';
import { projectVariables, type VariableChip } from './variables';
import { Action, Icon, Txt, styles, noteTypeface, useUI } from './ui';
import { PrivacyBadge, usePrivacyColors } from './Privacy';

const webChipText = { fontSize: 13, letterSpacing: -0.15, includeFontPadding: false, ...noteTypeface('600') };
const webChipIconSize = 13;
const webChipActionSize = 11;
const webChipFrame = { gap: 5, paddingHorizontal: 7, borderWidth: StyleSheet.hairlineWidth };
const webChipExtraWidth = Math.ceil(webChipIconSize + webChipActionSize
  + 2 * (webChipFrame.gap + webChipFrame.paddingHorizontal + webChipFrame.borderWidth));

export function Paragraph({ line, querySources, onQuery, onFormula, press, toggle, onDate, compact, selectedTag, variables, variableRawLine, selectedVariable, onVariable, onLink, onExpandLink, onResizeNoteLink, isLinkCompact }: {
  querySources?: TableSource[]; onQuery?: (query: TableQuery, range: Range) => void;
  onFormula?: (source: string, range: Range) => void;
  onLink?: (link: NoteLink) => void;
  onExpandLink?: (run: number, link: WebLink | FeedLink) => void;
  onResizeNoteLink?: (run: number, link: PositionLink) => void;
  isLinkCompact?: (run: number, link: WebLink | FeedLink) => boolean;
  variables?: VariableChip[]; variableRawLine?: string; selectedVariable?: number; onVariable?: (names: string[]) => void;
  line: string; press?: () => void; toggle?: () => void; onDate?: (tag: Tag, runIndex: number) => void; compact?: boolean; selectedTag?: number;
}) {
  const { language, c, t } = useUI();
  const { fontScale } = useWindowDimensions();
  const [width, setWidth] = useState(0);
  const [dateWidths, setDateWidths] = useState<Record<string, number>>({});
  const parsed = resolveQueries(parseBlockLine(line, 'p'), querySources ?? [], language);
  if (parsed.type !== 'text') return null;
  const { kind, checked, level, runs } = parsed;
  const done = kind === 'task' && !!checked;
  const heading = kind === 'heading';
  const projection = projectBlock(runs, language);
  const { text, spans } = projection;
  const hasFormula = spans.some(span => span.type === 'formula');
  const prose = withoutLinkLabels(projection);
  const chips = projectVariables(prose, variables, variableRawLine ?? line);
  const dateRanges = spans.filter(s => s.type === 'date').map(s => ({ start: s.start, end: s.end }));
  const timeMatches = extractTimesForDateRanges(prose, dateRanges);
  const timeBg = `${c.accent}2e`;
  const year = today().slice(0, 4);
  const dates = new Map(spans.flatMap(span => {
    if (!span.tag) return [];
    const { date, rhythm } = span.tag;
    const label = formatDate(date, language, { day: 'numeric', month: 'short', ...(date.startsWith(year) ? {} : { year: 'numeric' }) });
    return [[span.start, rhythm ? `${label}  ↻ ${rhythm.every}${rhythm.unit}` : label] as const];
  }));
  const dateText = { fontSize: 13, letterSpacing: -0.22, includeFontPadding: false, ...noteTypeface('600') };
  const chipKey = (chip: VariableChip) => {
    const { name, result, operation } = variableChipContent(chip);
    return JSON.stringify([fontScale, width, name, result, operation]);
  };
  const webSamples = new Map(spans.flatMap(span => {
    const link = span.link;
    if (!link || !('kind' in link) || (link.kind !== 'web' && link.kind !== 'feed')) return [];
    const key = `link:${fontScale}:${width}:${linkLabel(link)}`;
    return [[key, link] as const];
  }));
  const chipSamples = new Map(chips.filter(chip => !chip.occurrences?.length).map(chip => [chipKey(chip), chip]));
  return <View style={[styles.row, { alignItems: 'flex-start', gap: kind === 'task' ? 10 : 6,
    paddingLeft: compact ? Math.min(parsed.depth ?? 0, 7) * 22 : 0 }]}>
    {kind === 'task' ? <Pressable accessibilityRole="checkbox" accessibilityState={{ checked: done, disabled: !toggle }}
      accessibilityLabel={text || t('Zadanie', 'Task')} onPress={toggle ?? press} hitSlop={4}
      style={[styles.center, { marginTop: 4, width: 20, height: 20, borderRadius: 10, borderWidth: 1.5, borderColor: done ? c.accent : `${c.dim}88`, backgroundColor: done ? c.accent : undefined }]}>
      {done && <Icon name="checkmark" size={14} color={c.paper} />}
    </Pressable> : parsed.disclosure && compact ? <Icon name="chevron-down" size={12} color={c.dim} /> : kind === 'bullet' && !parsed.disclosure ? <Txt muted style={{ lineHeight: 27, fontSize: 13, width: 18, textAlign: 'center' }}>•</Txt> : null}
    <Pressable style={styles.grow} onPress={press} disabled={!press} onLayout={dates.size || chips.length || webSamples.size || hasFormula ? e => setWidth(e.nativeEvent.layout.width) : undefined}>
      {Array.from(new Set(dates.values())).map(label => {
        const key = `${fontScale}:${width}:${label}`;
        if (dateWidths[key] !== undefined) return null;
        return <View key={key} pointerEvents="none" accessibilityElementsHidden importantForAccessibility="no-hide-descendants"
          style={{ ...StyleSheet.absoluteFillObject, opacity: 0, alignItems: 'flex-start' }}>
          <Text style={dateText} onTextLayout={e => {
            const lines = e.nativeEvent.lines;
            const measured = lines.length === 1 ? Math.ceil(lines[0].width) + 29 : 0;
            setDateWidths(previous => previous[key] === measured ? previous : { ...previous, [key]: measured });
          }}>{label}</Text>
        </View>;
      })}
      {Array.from(webSamples, ([key, link]) => dateWidths[key] !== undefined ? null :
        <View key={key} pointerEvents="none" accessibilityElementsHidden importantForAccessibility="no-hide-descendants"
          style={{ ...StyleSheet.absoluteFillObject, opacity: 0, alignItems: 'flex-start' }}>
          <Text style={webChipText} onTextLayout={event => {
            const lines = event.nativeEvent.lines;
            const measured = lines.length === 1
              ? Math.min(Math.floor(width), Math.ceil(lines[0].width) + webChipExtraWidth)
              : Math.floor(width);
            setDateWidths(previous => previous[key] === measured ? previous : { ...previous, [key]: measured });
          }}>{linkLabel(link)}</Text>
        </View>)}
      {Array.from(chipSamples, ([key, chip]) => {
        if (dateWidths[key] !== undefined) return null;
        const { name, result, operation } = variableChipContent(chip);
        return <View key={key} pointerEvents="none" accessibilityElementsHidden importantForAccessibility="no-hide-descendants"
          style={{ ...StyleSheet.absoluteFillObject, opacity: 0, alignItems: 'flex-start' }}>
          <Text style={variableChipText} onTextLayout={e => {
            const lines = e.nativeEvent.lines;
            const measured = lines.length === 1 ? Math.ceil(lines[0].width) + variableChipExtraWidth(chip) : 0;
            setDateWidths(previous => previous[key] === measured ? previous : { ...previous, [key]: measured });
          }}>{name}{operation && <><Text style={variableChipOperation}>{operation}</Text><Text style={variableChipArrow}>→</Text></>}<Text style={variableChipValue}>{result}</Text></Text>
        </View>;
      })}
      <Txt style={{
        fontSize: heading ? (compact ? (level === 1 ? 22 : level === 3 ? 18 : 20) : (level === 1 ? 23 : level === 3 ? 19 : 21)) : 17,
        lineHeight: hasFormula ? undefined : heading ? 29 : 27,
        ...noteTypeface(heading ? '700' : '400'),
        letterSpacing: heading ? -0.65 : -0.25,
        includeFontPadding: false,
        textDecorationLine: done ? 'line-through' : 'none',
        color: done ? c.dim : heading ? c.ink : c.copy,
      }}>
        {spans.map(span => {
          const key = `${span.runIndex}:${span.start}`;
          if (span.type === 'formula') {
            return <InlineFormula key={key} source={span.text} color={done ? c.dim : c.ink} width={width}
              onPress={onFormula ? () => onFormula(span.text, { start: span.start, end: span.end }) : undefined} />;
          }
          if (span.query) {
            const q = span.query;
            return <Text key={key} style={{ ...noteTypeface('700'), fontSize: querySizes[q.size],
              color: q.highlight ? c.accent : c.ink, backgroundColor: q.highlight ? c.tint : undefined }}
              onPress={onQuery ? e => { e.stopPropagation(); onQuery(q, { start: span.start, end: span.end }); } : undefined}>
              {q.highlight && ' '}{span.text}{q.highlight && ' '}
            </Text>;
          }
          if (span.link) {
            const link = span.link;
            const pillWidth = dateWidths[`link:${fontScale}:${width}:${linkLabel(link)}`];
            const linkKind = 'kind' in link ? link.kind : undefined;
            const expandable = linkKind === 'feed' ||
              (linkKind === 'web' && !!validatePublicUrl((link as WebLink).url));
            const expand = linkKind && (linkKind === 'web' || linkKind === 'feed') && onExpandLink &&
              (isLinkCompact?.(span.runIndex, link as WebLink | FeedLink) ?? (link as WebLink | FeedLink).compact) && expandable
              ? () => onExpandLink(span.runIndex, link as WebLink | FeedLink) : undefined;
            const resize = 'kind' in link && link.kind === 'position' && onResizeNoteLink
              ? () => onResizeNoteLink(span.runIndex, link) : undefined;
            const web = linkKind === 'web' || linkKind === 'feed';
            if (web && pillWidth > webChipExtraWidth + 12 && pillWidth <= width) {
              return <WebChip key={key} link={link as WebLink | FeedLink} width={pillWidth} height={Math.ceil(22 * fontScale)}
                open={onLink} expand={expand} />;
            }
            return <Text key={key} accessibilityRole={expand ? 'button' : onLink ? 'link' : undefined}
              accessibilityHint={expand ? t('Rozwiń podgląd', 'Expand preview')
                : resize ? t('Przytrzymaj, aby zmienić widok linku', 'Hold to change link display') : undefined}
              accessibilityActions={resize ? [{ name: 'resize', label: t('Zmień widok linku', 'Change link display') }] : undefined}
              onAccessibilityAction={resize ? event => { if (event.nativeEvent.actionName === 'resize') resize(); } : undefined}
              onPress={expand || onLink ? event => { event.stopPropagation(); if (expand) expand(); else onLink?.(link); } : undefined}
              onLongPress={resize || expand && onLink ? event => {
                event.stopPropagation();
                if (resize) resize();
                else onLink?.(link);
              } : undefined}
              style={web ? [webChipText, { backgroundColor: c.wash, color: c.ink }]
                : [dateText, { backgroundColor: c.tint, color: c.accent }]}>{span.text}</Text>;
          }
          const label = dates.get(span.start);
          if (label && span.tag) {
            const pillWidth = dateWidths[`${fontScale}:${width}:${label}`];
            const selected = selectedTag === span.start;
            const foreground = selected ? c.onButton : c.accent;
            const background = selected ? c.button : c.tint;
            const tag = span.tag;
            const openDate = onDate ? (event: GestureResponderEvent) => {
              event.stopPropagation();
              onDate(tag, span.runIndex);
            } : undefined;
            if (pillWidth && pillWidth <= width) {
              const style = [styles.row, styles.center, { gap: 4, width: pillWidth, height: Math.ceil(22 * fontScale),
                backgroundColor: background, borderRadius: 7 }];
              const contents = <>
                <Icon name="calendar-clear-outline" size={13} color={foreground} />
                <Text style={[dateText, { color: foreground }]} numberOfLines={1}>{label}</Text>
              </>;
              return openDate
                ? <Pressable key={key} accessibilityRole="button" accessibilityLabel={label} onPress={openDate} style={style}>{contents}</Pressable>
                : <View key={key} style={style}>{contents}</View>;
            }
            return <Text key={key} onPress={openDate} accessibilityRole={openDate ? 'button' : undefined}
              style={[dateText, { backgroundColor: background, color: foreground }]}>
              {'\u00a0'}{label}{'\u00a0'}
            </Text>;
          }
          const textStyle = {
            ...noteTypeface(heading || span.marks?.bold ? '700' : '400', !!span.marks?.italic),
            textDecorationLine: done || span.marks?.strike ? ('line-through' as const) : ('none' as const),
          };
          const plain = (start: number, end: number) => splitTextByTimeMatches(text.slice(start, end), start, timeMatches)
            .map(seg => seg.highlighted
              ? <Text key={seg.key} style={{ backgroundColor: timeBg }}>{seg.text}</Text>
              : seg.text);
          let cursor = span.start;
          const pieces = chips.filter(chip => chip.end > span.start && chip.start < span.end).map(chip => {
            const prefix = plain(cursor, Math.max(cursor, chip.start));
            cursor = chip.end;
            const measured = dateWidths[chipKey(chip)];
            return <Text key={chip.start}>{prefix}{chip.start >= span.start && <InlineVariable chip={chip}
              inline width={measured && measured + 2 <= width ? measured : undefined} height={Math.ceil(variableChipHeight * fontScale)}
              selected={chip.rawStart === selectedVariable} open={onVariable} />}</Text>;
          });
          return <Text key={key} style={textStyle}>{pieces}{plain(cursor, Math.max(cursor, span.end))}</Text>;
        })}
        {!text && ' '}
      </Txt>
    </Pressable>
  </View>;
}

export function NotePreviewCard({ link, target, open, collapse }: {
  link: PositionLink; target?: Draft; open?: () => void; collapse?: () => void;
}) {
  const { c, t, language } = useUI();
  const excerpt = useMemo(() => {
    if (!target) return '';
    const start = Math.max(0, resolvePosition(link, target.body) - 1);
    return target.body.split('\n', start + 32).slice(start).flatMap(raw => {
      const id = mediaPattern.exec(raw)?.[1];
      if (!id) return snippet(raw.slice(0, 1024), language) || [];
      const media = target.media.find(item => item.id === id);
      return media ? media.title.trim() || t('Załącznik', 'Attachment') : [];
    }).slice(0, 3).join('\n');
  }, [target, link, language, t]);
  const title = target ? target.title.trim() || t('Bez tytułu', 'Untitled') : link.label;
  return <View style={{ marginTop: 4, marginBottom: 8, borderRadius: 12, borderWidth: StyleSheet.hairlineWidth,
    borderColor: c.line, overflow: 'hidden' }}>
    <Pressable accessibilityRole={open ? 'link' : undefined} onPress={open} style={({ pressed }) => ({
      padding: 11, gap: 7, backgroundColor: pressed ? c.tint : c.wash,
    })}>
      <View style={[styles.row, { gap: 8, paddingRight: collapse ? 36 : 0 }]}>
        <View style={[styles.center, { width: 31, height: 31, borderRadius: 8, backgroundColor: c.tint }]}>
          {target?.emoji ? <Txt style={{ fontSize: 17, includeFontPadding: false }}>{target.emoji}</Txt>
            : <Icon name="document-text-outline" size={16} color={c.accent} />}
        </View>
        <Txt numberOfLines={1} style={[styles.grow, { fontSize: 15, fontWeight: '700' }]}>{title}</Txt>
        {!!open && <Icon name="open-outline" size={15} color={c.dim} />}
      </View>
      <Txt muted numberOfLines={3} style={{ fontSize: 13, lineHeight: 19 }}>
        {target ? excerpt || t('Pusta notatka', 'Empty note') : t('Podgląd niedostępny', 'Preview unavailable')}
      </Txt>
    </Pressable>
    {collapse && <Action icon="contract-outline" label={t('Zwiń do pigułki', 'Collapse to pill')} size={16}
      onPress={collapse} color={c.dim} style={{ position: 'absolute', top: 5, right: 4, width: 42, height: 42 }} />}
  </View>;
}

function WebChip({ link, width, height, open, expand }: {
  link: WebLink | FeedLink; width: number; height: number;
  open?: (link: NoteLink) => void;
  expand?: () => void;
}) {
  const { c, t } = useUI();
  const url = expand ? undefined : faviconUrl(link);
  const [failed, setFailed] = useState<string>();
  const label = linkLabel(link);
  return <Pressable accessibilityRole={expand ? 'button' : open ? 'link' : undefined} accessibilityLabel={label}
    accessibilityHint={expand ? t('Rozwiń podgląd', 'Expand preview') : undefined}
    accessibilityActions={expand && open ? [{ name: 'openLink', label: t('Otwórz link', 'Open link') }] : undefined}
    onAccessibilityAction={expand && open ? event => { if (event.nativeEvent.actionName === 'openLink') open(link); } : undefined}
    onPress={expand || open ? event => { event.stopPropagation(); if (expand) expand(); else open?.(link); } : undefined}
    onLongPress={expand && open ? event => { event.stopPropagation(); open(link); } : undefined}
    style={({ pressed }) => [styles.row, styles.center, webChipFrame, {
      width, height, borderRadius: height / 2, borderColor: pressed ? c.accent : c.line,
      backgroundColor: pressed ? c.tint : c.wash,
    }]}>
    {url && failed !== url
      ? <Image source={{ uri: url }} style={{ width: webChipIconSize, height: webChipIconSize, borderRadius: 3 }} onError={() => setFailed(url)} />
      : <Icon name={link.kind === 'feed' ? 'logo-rss' : 'globe-outline'} size={webChipIconSize} color={c.accent} />}
    <Text numberOfLines={1} style={[webChipText, { flexShrink: 1, color: c.ink }]}>{label}</Text>
    <Icon name={expand ? 'expand-outline' : 'open-outline'} size={webChipActionSize} color={c.dim} />
  </Pressable>;
}

export const Preview = memo(function Preview({ note, book, first, showBook, open, menu, toggle, showStory, onConvertAudioToText, onSetAudioPolicy, variables, onVariable, linkedNotes, openLinkedNote }: {
  note: Note;
  variables?: Record<number, VariableChip[]>;
  onVariable?: (names: string[]) => void;
  book: Book;
  first: boolean;
  showBook: boolean;
  open: () => void;
  menu: () => void;
  toggle: (line: number) => void;
  showStory: ShowStory;
  linkedNotes: ReadonlyMap<string, Note>;
  openLinkedNote: (note: Note, line: number) => void;
  onConvertAudioToText?: (media: Media, plain?: boolean) => void;
  onSetAudioPolicy?: (media: Media, policy: AudioPolicy | null) => void;
}) {
  const { c, t } = useUI();
  const [bodyHeight, setBodyHeight] = useState(0);
  const privacy = usePrivacyColors();
  const querySources = useMemo(() => note.body.includes('@?{') ? tableSources(note, Array.from(linkedNotes.values()), note.hidden) : undefined, [note, linkedNotes]);
  const cap = 230;
  const preview = note.body.slice(0, 3000);
  const lastQuery = preview.lastIndexOf('@?{');
  const end = lastQuery > preview.lastIndexOf('}') ? lastQuery : preview.length;
  const lines = preview.slice(0, end).split('\n', 13);
  const overflow = bodyHeight > cap || lines.length > 12 || note.body.length > 3000;
  const surface = note.hidden ? privacy.surface : c.paper;
  return <View style={note.hidden ? {
    marginVertical: 10, paddingHorizontal: 15, paddingVertical: 14, borderRadius: 16,
    backgroundColor: surface, borderColor: privacy.line, borderWidth: StyleSheet.hairlineWidth, borderLeftWidth: 3,
  } : { paddingTop: first ? 17 : 25, paddingBottom: 18, borderBottomColor: c.line, borderBottomWidth: StyleSheet.hairlineWidth }}>
    {note.hidden && <View style={{ marginBottom: 9 }}><PrivacyBadge full /></View>}
    {showBook && <View style={[styles.row, { gap: 6, marginBottom: 5 }]}>
      <Icon name="book" size={15} color={book.color} />
      <Txt muted style={styles.small}>{book.name}</Txt>
    </View>}
    <View style={[styles.row, { gap: 5, marginBottom: 10 }]}>
      <Pressable accessibilityRole="button" onPress={open} style={[styles.row, styles.grow, { gap: 8 }]}>
        {!!note.emoji && <Txt style={{ fontSize: 27, minWidth: 31, includeFontPadding: false }}>{note.emoji}</Txt>}
        <Txt accessibilityRole="header" style={[styles.grow, { fontSize: 25, lineHeight: 32, fontWeight: '700', letterSpacing: -1.12, includeFontPadding: false }]}>{note.title || t('Bez tytułu', 'Untitled')}</Txt>
      </Pressable>
      <Action icon="ellipsis-horizontal" label={t('Opcje notatki', 'Note options')} onPress={menu} color={c.dim} size={20}
        style={{ width: 36, height: 36, marginRight: -7 }} />
    </View>
    {note.conflictOf && <Pressable onPress={menu} accessibilityRole="button">
      <Txt style={{color:c.accent}}>{t('Porównaj wersje', 'Compare versions')}</Txt>
    </Pressable>}
    {!!note.body && <View style={{ maxHeight: cap, overflow: 'hidden' }}>
      <View onLayout={e => setBodyHeight(e.nativeEvent.layout.height)} style={{ gap: 2, flexShrink: 0 }}>
        {lines.slice(0, 12).map((line, i) => {
          const mediaId = mediaPattern.exec(line)?.[1];
          const media = mediaId && note.media.find(m => m.id === mediaId);
          const block = !media && line.includes('-card|') ? parseBlockLine(line, 'card') : undefined;
          return media
            ? <View key={`${media.id}:${i}`} style={{ marginVertical: 10 }}><MediaBlock
                compact
                onBoard={open}
                block={media}
                showStory={showStory}
                note={note}
                writable={!book.readOnly}
                onConvertAudioToText={!book.readOnly && onConvertAudioToText ? plain => onConvertAudioToText(media, plain) : undefined}
                onSetAudioPolicy={!book.readOnly && onSetAudioPolicy ? policy => onSetAudioPolicy(media, policy) : undefined}
              /></View>
            : <View key={i}>
                <Paragraph compact querySources={querySources} line={line} variables={variables?.[i]} onVariable={onVariable} press={open}
                  toggle={book.readOnly ? undefined : () => toggle(i)} />
                {block?.type === 'text' && block.runs.map((run, index) => {
                  if (run.type !== 'link' || !('kind' in run.link) || run.link.kind !== 'position' || !run.link.preview) return null;
                  const link = run.link;
                  const linked = link.noteId ? linkedNotes.get(link.noteId) : note;
                  const target = linked?.bookId === note.bookId && (!linked.hidden || note.hidden) ? linked : undefined;
                  return <NotePreviewCard key={index} target={target} link={link}
                    open={target ? () => openLinkedNote(target, resolvePosition(link, target.body)) : undefined} />;
                })}
              </View>;
        })}
      </View>
      {overflow && <LinearGradient pointerEvents="none" colors={[`${surface}00`, surface]}
        style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 48 }} />}
    </View>}
    <Pressable accessibilityRole="button" style={[styles.row, { minHeight: 32, marginTop: 6, gap: 5, alignSelf: 'flex-start' }]} hitSlop={6} onPress={open}>
      <Txt muted style={{ fontSize: 13, fontWeight: '500' }}>{overflow ? t('Pokaż więcej', 'Show more') : t('Otwórz notatkę', 'Open note')}</Txt>
      <Icon name="chevron-forward" color={c.dim} size={12} />
    </Pressable>
  </View>;
}, (prev, next) => prev.note === next.note && prev.book === next.book && prev.first === next.first &&
  prev.showBook === next.showBook && prev.variables === next.variables &&
  (!(next.note.body.includes('-card|') || next.note.body.includes('@?{')) || prev.linkedNotes === next.linkedNotes));
