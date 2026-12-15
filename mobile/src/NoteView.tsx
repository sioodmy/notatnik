import { faviconUrl, linkLabel, type NoteLink, type WebLink } from './noteLinks';
import { LinearGradient } from 'expo-linear-gradient';
import { memo, useState } from 'react';
import { Image, Pressable, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import { formatDate, today, type Tag } from './dates';
import { MediaBlock, type ShowStory } from './Media';
import type { AudioPolicy, Book, Media, Note } from './model';
import { parseBlockLine, projectBlock, withoutLinkLabels } from './richText';
import { mediaPattern, type Range } from './text';
import { socialPreviewSource } from './socialPreviews';
import { extractTimesForDateRanges, splitTextByTimeMatches } from './timeNlp';
import { InlineVariable, variableChipContent, variableChipExtraWidth, variableChipHeight, variableChipText, variableChipValue } from './VariableView';
import { projectVariables, type VariableChip } from './variables';
import { Action, Icon, Txt, styles, noteTypeface, useUI } from './ui';

export function Paragraph({ line, press, toggle, onDate, compact, selectedTag, variables, variableRawLine, selectedVariable, onVariable, onLink, onExpandLink, isLinkCompact }: {
  onLink?: (link: NoteLink) => void;
  onExpandLink?: (run: number, link: WebLink) => void;
  isLinkCompact?: (run: number, link: WebLink) => boolean;
  variables?: VariableChip[]; variableRawLine?: string; selectedVariable?: number; onVariable?: (names: string[]) => void;
  line: string; press?: () => void; toggle?: () => void; onDate?: (tag: Tag, range: Range) => void; compact?: boolean; selectedTag?: number;
}) {
  const { language, c, t } = useUI();
  const { fontScale } = useWindowDimensions();
  const [width, setWidth] = useState(0);
  const [dateWidths, setDateWidths] = useState<Record<string, number>>({});
  const parsed = parseBlockLine(line, 'p');
  if (parsed.type !== 'text') return null;
  const { kind, checked, runs } = parsed;
  const done = kind === 'task' && !!checked;
  const heading = kind === 'heading';
  const projection = projectBlock(runs, language);
  const { text, spans } = projection;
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
  const dateText = { fontSize: 14.5, letterSpacing: -0.22, includeFontPadding: false, ...noteTypeface('600') };
  const chipKey = (chip: VariableChip) => {
    const { name, result } = variableChipContent(chip);
    return JSON.stringify([fontScale, width, name, result]);
  };
  const webSamples = new Map(spans.flatMap(span => {
    const link = span.link;
    if (!link || !('kind' in link) || link.kind !== 'web') return [];
    const key = `link:${fontScale}:${width}:${linkLabel(link)}`;
    return [[key, link] as const];
  }));
  const chipSamples = new Map(chips.filter(chip => !chip.occurrences?.length).map(chip => [chipKey(chip), chip]));
  return <View style={[styles.row, { alignItems: 'flex-start', gap: kind === 'task' ? 10 : 6 }]}>
    {kind === 'task' ? <Pressable accessibilityRole="checkbox" accessibilityState={{ checked: done, disabled: !toggle }}
      accessibilityLabel={text || t('Zadanie', 'Task')} onPress={toggle ?? press} hitSlop={4}
      style={[styles.center, { marginTop: 4, width: 20, height: 20, borderRadius: 10, borderWidth: 1.5, borderColor: done ? c.accent : `${c.dim}88`, backgroundColor: done ? c.accent : undefined }]}>
      {done && <Icon name="checkmark" size={14} color={c.paper} />}
    </Pressable> : kind === 'bullet' ? <Txt muted style={{ lineHeight: 27, fontSize: 13, width: 18, textAlign: 'center' }}>•</Txt> : null}
    <Pressable style={styles.grow} onPress={press} disabled={!press} onLayout={dates.size || chips.length || webSamples.size ? e => setWidth(e.nativeEvent.layout.width) : undefined}>
      {Array.from(new Set(dates.values())).map(label => {
        const key = `${fontScale}:${width}:${label}`;
        if (dateWidths[key] !== undefined) return null;
        return <View key={key} pointerEvents="none" accessibilityElementsHidden importantForAccessibility="no-hide-descendants"
          style={{ ...StyleSheet.absoluteFillObject, opacity: 0, alignItems: 'flex-start' }}>
          <Text style={dateText} onTextLayout={e => {
            const lines = e.nativeEvent.lines;
            const measured = lines.length === 1 ? Math.ceil(lines[0].width) + 27 : 0;
            setDateWidths(previous => previous[key] === measured ? previous : { ...previous, [key]: measured });
          }}>{label}</Text>
        </View>;
      })}
      {Array.from(webSamples, ([key, link]) => dateWidths[key] !== undefined ? null :
        <View key={key} pointerEvents="none" accessibilityElementsHidden importantForAccessibility="no-hide-descendants"
          style={{ ...StyleSheet.absoluteFillObject, opacity: 0, alignItems: 'flex-start' }}>
          <Text style={dateText} onTextLayout={event => {
            const lines = event.nativeEvent.lines;
            const measured = lines.length === 1 ? Math.ceil(lines[0].width) + 32 : 0;
            setDateWidths(previous => previous[key] === measured ? previous : { ...previous, [key]: measured });
          }}>{linkLabel(link)}</Text>
        </View>)}
      {Array.from(chipSamples, ([key, chip]) => {
        if (dateWidths[key] !== undefined) return null;
        const { name, result } = variableChipContent(chip);
        return <View key={key} pointerEvents="none" accessibilityElementsHidden importantForAccessibility="no-hide-descendants"
          style={{ ...StyleSheet.absoluteFillObject, opacity: 0, alignItems: 'flex-start' }}>
          <Text style={variableChipText} onTextLayout={e => {
            const lines = e.nativeEvent.lines;
            const measured = lines.length === 1 ? Math.ceil(lines[0].width) + variableChipExtraWidth : 0;
            setDateWidths(previous => previous[key] === measured ? previous : { ...previous, [key]: measured });
          }}>{name}<Text style={variableChipValue}>{result}</Text></Text>
        </View>;
      })}
      <Txt style={{
        fontSize: heading ? (compact ? 20 : 21) : 17,
        lineHeight: heading ? 29 : 27,
        ...noteTypeface(heading ? '700' : '400'),
        letterSpacing: heading ? -0.65 : -0.25,
        includeFontPadding: false,
        textDecorationLine: done ? 'line-through' : 'none',
        color: done ? c.dim : heading ? c.ink : c.copy,
      }}>
        {spans.map(span => {
          const key = `${span.runIndex}:${span.start}`;
          if (span.link) {
            const link = span.link;
            const pillWidth = dateWidths[`link:${fontScale}:${width}:${linkLabel(link)}`];
            const expand = 'kind' in link && link.kind === 'web' && onExpandLink &&
              (isLinkCompact?.(span.runIndex, link) ?? link.compact) && socialPreviewSource(link)
              ? () => onExpandLink(span.runIndex, link) : undefined;
            if ('kind' in link && link.kind === 'web' && pillWidth && pillWidth <= width) {
              return <WebChip key={key} link={link} width={pillWidth} height={Math.ceil(21 * fontScale)}
                labelStyle={dateText} open={onLink} expand={expand} />;
            }
            return <Text key={key} accessibilityRole={expand ? 'button' : onLink ? 'link' : undefined}
              accessibilityHint={expand ? t('Rozwiń podgląd', 'Expand preview') : undefined}
              onPress={expand || onLink ? event => { event.stopPropagation(); if (expand) expand(); else onLink?.(link); } : undefined}
              onLongPress={expand && onLink ? event => { event.stopPropagation(); onLink(link); } : undefined}
              style={[dateText, { backgroundColor: c.tint, color: c.accent }]}>{span.text}</Text>;
          }
          const label = dates.get(span.start);
          if (label && span.tag) {
            const pillWidth = dateWidths[`${fontScale}:${width}:${label}`];
            const selected = selectedTag === span.start;
            const foreground = selected ? c.onButton : c.accent;
            const background = selected ? c.button : c.tint;
            if (!onDate && pillWidth && pillWidth <= width) return <View key={key}
                style={[styles.row, styles.center, { gap: 4, width: pillWidth, height: Math.ceil(20 * fontScale), backgroundColor: background, borderRadius: 7 }]}>
                <Icon name="calendar-clear-outline" size={13} color={foreground} />
                <Text style={[dateText, { color: foreground }]} numberOfLines={1}>{label}</Text>
              </View>;
            const tag = span.tag;
            return <Text key={key} onPress={onDate ? event => {
              event.stopPropagation();
              onDate(tag, { start: span.start, end: span.end });
            } : undefined} style={[dateText, { backgroundColor: background, color: foreground }]}>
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

function WebChip({ link, width, height, labelStyle, open, expand }: {
  link: WebLink; width: number; height: number; labelStyle: React.ComponentProps<typeof Text>['style'];
  open?: (link: NoteLink) => void;
  expand?: () => void;
}) {
  const { c, t } = useUI();
  const url = faviconUrl(link);
  const [failed, setFailed] = useState<string>();
  const label = linkLabel(link);
  return <Pressable accessibilityRole={expand ? 'button' : open ? 'link' : undefined} accessibilityLabel={label}
    accessibilityHint={expand ? t('Rozwiń podgląd', 'Expand preview') : undefined}
    accessibilityActions={expand && open ? [{ name: 'openLink', label: t('Otwórz link', 'Open link') }] : undefined}
    onAccessibilityAction={expand && open ? event => { if (event.nativeEvent.actionName === 'openLink') open(link); } : undefined}
    onPress={expand || open ? event => { event.stopPropagation(); if (expand) expand(); else open?.(link); } : undefined}
    onLongPress={expand && open ? event => { event.stopPropagation(); open(link); } : undefined}
    style={[styles.row, styles.center, { width, height, gap: 5, paddingHorizontal: 6, borderRadius: 7, backgroundColor: c.tint }]}>
    {expand ? <Icon name="expand-outline" size={13} color={c.accent} /> : url && failed !== url
      ? <Image source={{ uri: url }} style={{ width: 14, height: 14, borderRadius: 2 }} onError={() => setFailed(url)} />
      : <Icon name="open-outline" size={13} color={c.accent} />}
    <Text numberOfLines={1} style={[labelStyle, { flexShrink: 1, color: c.accent }]}>{label}</Text>
  </Pressable>;
}

export const Preview = memo(function Preview({ note, book, first, showBook, open, menu, toggle, showStory, onConvertAudioToText, onSetAudioPolicy, variables, onVariable }: {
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
  onConvertAudioToText?: (media: Media) => void;
  onSetAudioPolicy?: (media: Media, policy: AudioPolicy | null) => void;
}) {
  const { c, t } = useUI();
  const [bodyHeight, setBodyHeight] = useState(0);
  const cap = 230;
  const lines = note.body.slice(0, 3000).split('\n', 13);
  const overflow = bodyHeight > cap || lines.length > 12 || note.body.length > 3000;
  return <View style={{ paddingTop: first ? 17 : 25, paddingBottom: 18, borderBottomColor: c.line, borderBottomWidth: StyleSheet.hairlineWidth }}>
    {showBook && <View style={[styles.row, { gap: 6, marginBottom: 5 }]}>
      <Icon name="book" size={15} color={book.color} />
      <Txt muted style={styles.small}>{book.name}</Txt>
    </View>}
    <View style={[styles.row, { gap: 5, marginBottom: 10 }]}>
      <Pressable accessibilityRole="button" onPress={open} style={[styles.row, styles.grow, { gap: 8 }]}>
        {!!note.emoji && <Txt style={{ fontSize: 27, minWidth: 31, includeFontPadding: false }}>{note.emoji}</Txt>}
        <Txt accessibilityRole="header" style={[styles.grow, { fontSize: 25, lineHeight: 32, fontWeight: '700', letterSpacing: -1.12, includeFontPadding: false }]}>{note.title || t('Bez tytułu', 'Untitled')}</Txt>
        {note.hidden && <Icon name="lock-closed" size={16} color={c.dim} />}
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
          return media
            ? <View key={`${media.id}:${i}`} style={{ marginVertical: 10 }}><MediaBlock
                compact
                onBoard={open}
                block={media}
                showStory={showStory}
                note={note}
                writable={!book.readOnly}
                onConvertAudioToText={!book.readOnly && onConvertAudioToText ? () => onConvertAudioToText(media) : undefined}
                onSetAudioPolicy={!book.readOnly && onSetAudioPolicy ? policy => onSetAudioPolicy(media, policy) : undefined}
              /></View>
            : <Paragraph compact key={i} line={line} variables={variables?.[i]} onVariable={onVariable} press={open} toggle={book.readOnly ? undefined : () => toggle(i)} />;
        })}
      </View>
      {overflow && <LinearGradient pointerEvents="none" colors={[`${c.paper}00`, c.paper]}
        style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 48 }} />}
    </View>}
    <Pressable accessibilityRole="button" style={[styles.row, { minHeight: 32, marginTop: 6, gap: 5, alignSelf: 'flex-start' }]} hitSlop={6} onPress={open}>
      <Txt muted style={{ fontSize: 13, fontWeight: '500' }}>{overflow ? t('Pokaż więcej', 'Show more') : t('Otwórz notatkę', 'Open note')}</Txt>
      <Icon name="chevron-forward" color={c.dim} size={12} />
    </Pressable>
  </View>;
}, (prev, next) => prev.note === next.note && prev.book === next.book && prev.first === next.first && prev.showBook === next.showBook && prev.variables === next.variables);
