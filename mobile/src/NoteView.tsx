import { LinearGradient } from 'expo-linear-gradient';
import { memo, useState } from 'react';
import { Pressable, StyleSheet, Text, useWindowDimensions, View } from 'react-native';
import { formatDate, today, type Tag } from './dates';
import { MediaBlock, type ShowStory } from './Media';
import type { AudioPolicy, Book, Media, Note } from './model';
import { parseBlockLine, projectBlock } from './richText';
import { mediaPattern, type Range } from './text';
import { Action, Icon, Txt, styles, typeface, useUI } from './ui';

export function Paragraph({ line, press, toggle, onDate, compact, selectedTag }: {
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
  const { text, spans } = projectBlock(runs, language);
  const year = today().slice(0, 4);
  const dates = new Map(spans.flatMap(span => {
    if (!span.tag) return [];
    const { date, rhythm } = span.tag;
    const label = formatDate(date, language, { day: 'numeric', month: 'short', ...(date.startsWith(year) ? {} : { year: 'numeric' }) });
    return [[span.start, rhythm ? `${label}  ↻ ${rhythm.every}${rhythm.unit}` : label] as const];
  }));
  const dateText = { fontSize: 14.5, letterSpacing: -0.22, includeFontPadding: false, ...typeface('600') };
  return <View style={[styles.row, { alignItems: 'flex-start', gap: kind === 'task' ? 10 : 6 }]}>
    {kind === 'task' ? <Pressable accessibilityRole="checkbox" accessibilityState={{ checked: done, disabled: !toggle }}
      accessibilityLabel={text || t('Zadanie', 'Task')} onPress={toggle ?? press} hitSlop={4}
      style={[styles.center, { marginTop: 4, width: 20, height: 20, borderRadius: 10, borderWidth: 1.5, borderColor: done ? c.coral : `${c.dim}88`, backgroundColor: done ? c.coral : undefined }]}>
      {done && <Icon name="checkmark" size={14} color="#fff" />}
    </Pressable> : kind === 'bullet' ? <Txt muted style={{ lineHeight: 27, fontSize: 13, width: 18, textAlign: 'center' }}>•</Txt> : null}
    <Pressable style={styles.grow} onPress={press} disabled={!press} onLayout={dates.size ? e => setWidth(e.nativeEvent.layout.width) : undefined}>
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
      <Txt style={{
        fontSize: heading ? (compact ? 20 : 21) : 17,
        lineHeight: heading ? 29 : 27,
        fontWeight: heading ? '700' : '400',
        letterSpacing: heading ? -0.65 : -0.25,
        includeFontPadding: false,
        textDecorationLine: done ? 'line-through' : 'none',
        color: done ? c.dim : heading ? c.ink : c.copy,
      }}>
        {spans.map(span => {
          const key = `${span.runIndex}:${span.start}`;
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
          return <Text key={key} style={{
            ...typeface(heading || span.marks?.bold ? '700' : '400', !!span.marks?.italic),
            textDecorationLine: done || span.marks?.strike ? 'line-through' : 'none',
          }}>{span.text}</Text>;
        })}
        {!text && ' '}
      </Txt>
    </Pressable>
  </View>;
}

export const Preview = memo(function Preview({ note, book, first, showBook, open, menu, toggle, showStory, onConvertAudioToText, onSetAudioPolicy }: {
  note: Note;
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
                block={media}
                showStory={showStory}
                note={note}
                writable={!book.readOnly}
                onConvertAudioToText={!book.readOnly && onConvertAudioToText ? () => onConvertAudioToText(media) : undefined}
                onSetAudioPolicy={!book.readOnly && onSetAudioPolicy ? policy => onSetAudioPolicy(media, policy) : undefined}
              /></View>
            : <Paragraph compact key={i} line={line} press={open} toggle={book.readOnly ? undefined : () => toggle(i)} />;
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
}, (prev, next) => prev.note === next.note && prev.book === next.book && prev.first === next.first && prev.showBook === next.showBook);
