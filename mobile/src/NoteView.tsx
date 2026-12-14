import { LinearGradient } from 'expo-linear-gradient';
import { memo, useState } from 'react';
import { Pressable, Text, View } from 'react-native';
import type { Tag } from './dates';
import { MediaBlock, type ShowStory } from './Media';
import type { AudioPolicy, Book, Media, Note } from './model';
import { formatDatePill, parseBlockLine, projectBlock } from './richText';
import { mediaPattern, type Range } from './text';
import { Action, Icon, Txt, styles, useUI } from './ui';

export function Paragraph({ line, press, toggle, onDate, compact, selectedTag }: {
  line: string; press?: () => void; toggle?: () => void; onDate?: (tag: Tag, range: Range) => void; compact?: boolean; selectedTag?: number;
}) {
  const { language, c, t } = useUI();
  const parsed = parseBlockLine(line, 'p');
  if (parsed.type !== 'text') return null;
  const { kind, checked, runs } = parsed;
  const done = kind === 'task' && !!checked;
  const heading = kind === 'heading';
  const { text, spans: visibleSpans } = projectBlock(runs, language);
  return <View style={[styles.row, { alignItems: 'flex-start', minHeight: compact ? 25 : 30, gap: 6 }]}>
    {kind === 'task' ? <Pressable accessibilityRole="checkbox" accessibilityState={{ checked: done, disabled: !toggle }}
      accessibilityLabel={text || t('Zadanie', 'Task')} onPress={toggle ?? press} hitSlop={4} style={{ paddingTop: 1, paddingRight: 3 }}>
      <Icon name={done ? 'checkmark-circle' : 'ellipse-outline'} color={done ? c.accent : c.dim} size={23} />
    </Pressable> : kind === 'bullet' ? <Txt muted style={{ lineHeight: compact ? 25 : 27, width: 18, textAlign: 'center' }}>•</Txt> : null}
    <Pressable style={styles.grow} onPress={press} disabled={!press}>
      <Txt style={{
        fontSize: heading ? (compact ? 18 : 22) : compact ? 16 : 18,
        lineHeight: heading ? (compact ? 26 : 30) : compact ? 25 : 27,
        fontWeight: heading ? '700' : '400',
        letterSpacing: heading ? -0.4 : -0.2,
        textDecorationLine: done ? 'line-through' : 'none',
        color: done ? c.dim : c.ink,
      }}>
        {visibleSpans.map(span => span.type === 'date' && span.tag
          ? <Text key={`${span.runIndex}:${span.start}`} onPress={onDate ? event => {
            event.stopPropagation();
            onDate(span.tag!, { start: span.start, end: span.end });
          } : undefined}
            style={{
              backgroundColor: selectedTag === span.start ? c.button : c.tint,
              color: selectedTag === span.start ? '#fff' : c.accent,
              fontSize: compact ? 14 : 15,
              fontWeight: '600',
            }}>
            {formatDatePill(span.tag, language)}
          </Text>
          : <Text key={`${span.runIndex}:${span.start}`} style={{
            fontWeight: heading || span.marks?.bold ? '700' : '400',
            fontStyle: span.marks?.italic ? 'italic' : 'normal',
            textDecorationLine: done || span.marks?.strike ? 'line-through' : 'none',
          }}>{span.text}</Text>)}
        {!text && ' '}
      </Txt>
    </Pressable>
  </View>;
}

export const Preview = memo(function Preview({ note, book, showBook, open, menu, toggle, showStory, onConvertAudioToText, onSetAudioPolicy }: {
  note: Note;
  book: Book;
  showBook: boolean;
  open: () => void;
  menu: () => void;
  toggle: (line: number) => void;
  showStory: ShowStory;
  onConvertAudioToText?: (media: Media) => void;
  onSetAudioPolicy?: (media: Media, policy: AudioPolicy | null) => void;
}) {
  const { c, t } = useUI();
  const [overflow, setOverflow] = useState(false);
  const cap = 230;
  // Only lay out enough of a long note to detect overflow.
  const lines = note.body.slice(0, 3000).split('\n', 12);
  return <View style={{ paddingVertical: 20, borderBottomColor: c.line, borderBottomWidth: 1 }}>
    {showBook && <View style={[styles.row, { gap: 6, marginBottom: 5 }]}>
      <Icon name="book" size={15} color={book.color} />
      <Txt muted style={styles.small}>{book.name}</Txt>
    </View>}
    <View style={styles.row}>
      <Pressable accessibilityRole="button" onPress={open} style={[styles.row, styles.grow]}>
        {!!note.emoji && <Txt style={{ fontSize: 26 }}>{note.emoji}</Txt>}
        <Txt numberOfLines={2} style={[styles.heading, styles.grow, { fontSize: 22 }]}>{note.title || t('Bez tytułu', 'Untitled')}</Txt>
        {note.hidden && <Icon name="lock-closed" size={16} color={c.dim} />}
      </Pressable>
      <Action icon="ellipsis-horizontal" label={t('Opcje notatki', 'Note options')} onPress={menu} color={c.dim} />
    </View>
    {note.conflictOf && <Pressable onPress={menu} accessibilityRole="button">
      <Txt style={{color:c.accent}}>{t('Porównaj wersje', 'Compare versions')}</Txt>
    </Pressable>}
    {!!note.body && <View style={{ maxHeight: cap, overflow: 'hidden', marginTop: 6 }}>
      <View onLayout={e => setOverflow(e.nativeEvent.layout.height > cap)} style={{ gap: 4, flexShrink: 0 }}>
        {lines.map((line, i) => {
          const mediaId = mediaPattern.exec(line)?.[1];
          const media = mediaId && note.media.find(m => m.id === mediaId);
          return media
            ? <MediaBlock
                key={`${media.id}:${i}`}
                compact
                block={media}
                showStory={showStory}
                note={note}
                writable={!book.readOnly}
                onConvertAudioToText={!book.readOnly && onConvertAudioToText ? () => onConvertAudioToText(media) : undefined}
                onSetAudioPolicy={!book.readOnly && onSetAudioPolicy ? policy => onSetAudioPolicy(media, policy) : undefined}
              />
            : <Paragraph compact key={i} line={line} press={open} toggle={book.readOnly ? undefined : () => toggle(i)} />;
        })}
      </View>
      {overflow && <LinearGradient pointerEvents="none" colors={[`${c.paper}00`, c.paper]}
        style={{ position: 'absolute', left: 0, right: 0, bottom: 0, height: 48 }} />}
    </View>}
    {overflow && !!note.body && <Pressable accessibilityRole="button" style={[styles.row, { minHeight: 40, gap: 4 }]} onPress={open}>
      <Txt style={{ color: c.accent, fontWeight: '500' }}>{t('Pokaż więcej', 'Show more')}</Txt>
      <Icon name="chevron-forward" color={c.accent} size={15} />
    </Pressable>}
  </View>;
}, (prev, next) => prev.note === next.note && prev.book === next.book && prev.showBook === next.showBook);
