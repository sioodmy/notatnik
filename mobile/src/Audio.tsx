import { linkLabel } from './noteLinks';
import { useAudioPlayer, useAudioPlayerStatus } from 'expo-audio';
import { createContext, useCallback, useContext, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Pressable,
  ScrollView,
  Share,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import { removeCached, stageAudio } from './files';
import { mediaBytes, type Attachment, type AudioPolicy, type Media } from './model';
import { formatDatePill, parseInlineRuns } from './richText';
import {
  daysUntilCleanup,
  effectiveCleanupDays,
  findTextMatches,
  formatBytes,
  formatDuration,
  parseTranscriptSegments,
  previewExcerpt,
  renderPlainTranscriptSegment,
  wordCount,
  type TextMatch,
  type TranscriptSegment,
} from './transcript';
import { Action, Button, Icon, Txt, styles, useUI } from './ui';
import {
  onWhisperProgress,
  onWhisperStatus,
  onWhisperTranscript,
  requestNoteTranscription,
  type WhisperStatus,
} from './whisperRuntime';

export const Playback = createContext<{ active?: string; select: (id?: string) => void }>({ select: () => {} });

type SeekRequest = { secs: number; seq: number };
type DisplayPiece = { kind: 'text' | 'date'; text: string };
type RenderedSegment = {
  seg: TranscriptSegment;
  index: number;
  pieces: DisplayPiece[];
  visible: string;
  matches: TextMatch[];
  matchOffset: number;
};

function nextAudioPolicy(current?: AudioPolicy): AudioPolicy | null {
  switch (current) {
    case undefined:
      return 'keep';
    case 'keep':
      return 'auto7';
    case 'auto7':
      return 'auto14';
    case 'auto14':
      return 'auto30';
    case 'auto30':
      return 'auto90';
    case 'auto90':
      return null;
  }
}

function policyLabel(policy: AudioPolicy | undefined, t: (pl: string, en: string) => string): string {
  switch (policy) {
    case 'keep':
      return t('Zachowaj audio', 'Keep audio');
    case 'auto7':
      return t('Auto-tekst 7d', 'Auto-text 7d');
    case 'auto14':
      return t('Auto-tekst 14d', 'Auto-text 14d');
    case 'auto30':
      return t('Auto-tekst 30d', 'Auto-text 30d');
    case 'auto90':
      return t('Auto-tekst 90d', 'Auto-text 90d');
    default:
      return t('Reguła: domyślna', 'Rule: default');
  }
}

function buildDisplayPieces(text: string, language: 'pl' | 'en'): DisplayPiece[] {
  return parseInlineRuns(text).map(run =>
    run.type === 'date'
      ? { kind: 'date', text: formatDatePill(run.tag, language) }
      : { kind: 'text', text: run.type === 'link' ? linkLabel(run.link) : run.type === 'query' ? '▦' : run.text },
  );
}

function HighlightedSegmentText({
  pieces,
  matches,
  matchOffset,
  activeMatch,
}: {
  pieces: DisplayPiece[];
  matches: TextMatch[];
  matchOffset: number;
  activeMatch: number;
}) {
  const { c } = useUI();

  if (matches.length === 0) {
    return (
      <Txt selectable style={{ flex: 1, fontSize: 13.5, lineHeight: 20.5 }}>
        {pieces.map((p, idx) =>
          p.kind === 'date' ? (
            <Text
              key={idx}
              style={{
                backgroundColor: c.tint,
                color: c.accent,
                fontSize: 12.5,
                fontWeight: '600',
              }}>
              {p.text}
            </Text>
          ) : (
            <Text key={idx}>{p.text}</Text>
          ),
        )}
      </Txt>
    );
  }

  const nodes: React.ReactNode[] = [];
  let pieceStart = 0;
  let keyCounter = 0;

  for (const piece of pieces) {
    const pieceEnd = pieceStart + piece.text.length;
    let cursor = pieceStart;

    for (let mIdx = 0; mIdx < matches.length; mIdx++) {
      const m = matches[mIdx];
      if (m.end <= pieceStart) continue;
      if (m.start >= pieceEnd) break;

      const hitStart = Math.max(m.start, pieceStart);
      const hitEnd = Math.min(m.end, pieceEnd);

      if (hitStart > cursor) {
        const slice = piece.text.slice(cursor - pieceStart, hitStart - pieceStart);
        nodes.push(
          piece.kind === 'date' ? (
            <Text
              key={keyCounter++}
              style={{ backgroundColor: c.tint, color: c.accent, fontSize: 12.5, fontWeight: '600' }}>
              {slice}
            </Text>
          ) : (
            <Text key={keyCounter++}>{slice}</Text>
          ),
        );
      }

      const hitSlice = piece.text.slice(hitStart - pieceStart, hitEnd - pieceStart);
      const isCurrent = matchOffset + mIdx === activeMatch;
      nodes.push(
        <Text
          key={keyCounter++}
          style={{
            backgroundColor: isCurrent ? c.button : c.tint,
            color: isCurrent ? c.onButton : c.accent,
            fontWeight: isCurrent ? '700' : '600',
          }}>
          {hitSlice}
        </Text>,
      );
      cursor = hitEnd;
    }

    if (cursor < pieceEnd) {
      const tail = piece.text.slice(cursor - pieceStart);
      nodes.push(
        piece.kind === 'date' ? (
          <Text
            key={keyCounter++}
            style={{ backgroundColor: c.tint, color: c.accent, fontSize: 12.5, fontWeight: '600' }}>
            {tail}
          </Text>
        ) : (
          <Text key={keyCounter++}>{tail}</Text>
        ),
      );
    }

    pieceStart = pieceEnd;
  }

  return (
    <Txt selectable style={{ flex: 1, fontSize: 13.5, lineHeight: 20.5 }}>
      {nodes}
    </Txt>
  );
}

function TranscriptDrawer({
  transcript,
  title,
  initialSearchOpen,
  onSeekTimestamp,
  writable,
  audioBytes,
  audioPolicy,
  onConvertAudioToText,
  onSetAudioPolicy,
  onCollapse,
}: {
  transcript: string;
  title?: string;
  initialSearchOpen?: boolean;
  onSeekTimestamp?: (secs: number) => void;
  writable?: boolean;
  audioBytes?: number;
  audioPolicy?: AudioPolicy;
  onConvertAudioToText?: (plain?: boolean) => void;
  onSetAudioPolicy?: (policy: AudioPolicy | null) => void;
  onCollapse?: () => void;
}) {
  const { c, t, language } = useUI();
  const segments = useMemo(() => parseTranscriptSegments(transcript), [transcript]);
  const longText = segments.length >= 3 || transcript.length >= 340;
  const [searchOpen, setSearchOpen] = useState(Boolean(initialSearchOpen || longText));
  const [query, setQuery] = useState('');
  const [grepOnly, setGrepOnly] = useState(false);
  const [activeMatch, setActiveMatch] = useState(0);
  const scrollRef = useRef<ScrollView>(null);
  const searchInputRef = useRef<TextInput>(null);
  const segY = useRef(new Map<number, number>());

  useEffect(() => {
    if (initialSearchOpen) {
      setSearchOpen(true);
      const timer = setTimeout(() => searchInputRef.current?.focus(), 60);
      return () => clearTimeout(timer);
    }
  }, [initialSearchOpen]);

  const { rendered, totalMatches, matchToSegIndex } = useMemo(() => {
    const out: RenderedSegment[] = [];
    const mToSeg: number[] = [];
    let running = 0;
    const trimmed = query.trim();

    for (let i = 0; i < segments.length; i++) {
      const seg = segments[i];
      const pieces = buildDisplayPieces(seg.text, language);
      const visible = pieces.map(p => p.text).join('');
      const matches = trimmed ? findTextMatches(visible, trimmed) : [];
      out.push({ seg, index: i, pieces, visible, matches, matchOffset: running });
      for (let k = 0; k < matches.length; k++) mToSeg.push(i);
      running += matches.length;
    }

    return { rendered: out, totalMatches: running, matchToSegIndex: mToSeg };
  }, [segments, language, query]);

  const clampedMatch = totalMatches > 0 ? Math.min(activeMatch, totalMatches - 1) : 0;

  useEffect(() => {
    setActiveMatch(0);
  }, [query, transcript]);

  const scrollToMatch = useCallback(
    (nextIdx: number) => {
      const segIdx = matchToSegIndex[nextIdx];
      if (segIdx === undefined) return;
      const y = segY.current.get(segIdx);
      if (y !== undefined) {
        scrollRef.current?.scrollTo({ y: Math.max(0, y - 14), animated: true });
      }
    },
    [matchToSegIndex],
  );

  const stepMatch = useCallback(
    (delta: number) => {
      if (totalMatches === 0) return;
      const next = (clampedMatch + delta + totalMatches) % totalMatches;
      setActiveMatch(next);
      scrollToMatch(next);
    },
    [clampedMatch, scrollToMatch, totalMatches],
  );

  const hasQuery = query.trim().length > 0;
  const visibleRows = hasQuery && grepOnly ? rendered.filter(r => r.matches.length > 0) : rendered;

  const activeSegIndex = totalMatches > 0 ? matchToSegIndex[clampedMatch] : -1;

  const shareTranscript = useCallback(() => {
    const plain = segments
      .map(seg => {
        const body = renderPlainTranscriptSegment(seg.text, language);
        return seg.timeLabel ? `[${seg.timeLabel}] ${body}` : body;
      })
      .join('\n');
    void Share.share({
      title: title || t('Transkrypcja', 'Transcript'),
      message: plain,
    }).catch(() => {});
  }, [language, segments, t, title]);

  const confirmConvert = useCallback(() => {
    if (!onConvertAudioToText) return;
    const saved = audioBytes ? formatBytes(audioBytes) : '';
    Alert.alert(
      t('Zamienić głosówkę na blok tekstu?', 'Convert voice note to text block?'),
      saved
        ? t(
            `Nagranie audio (${saved}) zostanie usunięte, a pełna transkrypcja (wraz z tagami dat i wyszukiwaniem) pozostanie jako zwijany blok tekstu.`,
            `Audio (${saved}) will be removed while keeping the full searchable transcript and date tags as a collapsible text block.`,
          )
        : t(
            'Nagranie audio zostanie usunięte, a pełna transkrypcja pozostanie jako zwijany blok tekstu.',
            'Audio will be removed while keeping the full transcript as a collapsible text block.',
          ),
      [
        { text: t('Anuluj', 'Cancel'), style: 'cancel' },
        { text: t('Zamień na tekst', 'Convert to text'), style: 'destructive', onPress: () => onConvertAudioToText?.() },
      ],
    );
  }, [audioBytes, onConvertAudioToText, t]);

  const confirmInsertText = () => {
    Alert.alert(
      t('Wstawić transkrypcję do notatki?', 'Insert transcript into the note?'),
      t(
        'Nagranie zostanie usunięte, a transkrypcja zajmie jego miejsce jako edytowalny tekst.',
        'The recording will be replaced with editable transcript text.',
      ),
      [
        { text: t('Anuluj', 'Cancel'), style: 'cancel' },
        { text: t('Zastąp tekstem', 'Replace with text'), style: 'destructive', onPress: () => onConvertAudioToText?.(true) },
      ],
    );
  };

  return (
    <View style={{ marginTop: 8, paddingTop: 8, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line }}>
      {searchOpen && (
        <View
          style={[
            styles.row,
            {
              backgroundColor: c.paper,
              borderRadius: 12,
              borderWidth: StyleSheet.hairlineWidth,
              borderColor: hasQuery ? c.accent : c.line,
              paddingHorizontal: 8,
              height: 36,
              gap: 6,
              marginBottom: 8,
            },
          ]}>
          <Icon name="search-outline" size={15} color={hasQuery ? c.accent : c.dim} />
          <TextInput
            ref={searchInputRef}
            value={query}
            onChangeText={setQuery}
            placeholder={t('Szukaj / grep (re:…)', 'Search / grep (re:…)')}
            placeholderTextColor={c.dim}
            autoCapitalize="none"
            autoCorrect={false}
            returnKeyType="search"
            onSubmitEditing={() => stepMatch(1)}
            style={{
              flex: 1,
              color: c.ink,
              fontSize: 13,
              paddingVertical: 0,
            }}
          />
          {hasQuery && (
            <>
              <Txt
                muted
                style={{
                  fontSize: 11.5,
                  fontVariant: ['tabular-nums'],
                  color: totalMatches > 0 ? c.accent : c.dim,
                  fontWeight: '600',
                }}>
                {totalMatches > 0 ? `${clampedMatch + 1}/${totalMatches}` : '0'}
              </Txt>
              {totalMatches > 1 && (
                <>
                  <Pressable
                    accessibilityRole="button"
                    accessibilityLabel={t('Poprzednie trafienie', 'Previous match')}
                    onPress={() => stepMatch(-1)}
                    hitSlop={6}>
                    <Icon name="chevron-up" size={16} color={c.ink} />
                  </Pressable>
                  <Pressable
                    accessibilityRole="button"
                    accessibilityLabel={t('Następne trafienie', 'Next match')}
                    onPress={() => stepMatch(1)}
                    hitSlop={6}>
                    <Icon name="chevron-down" size={16} color={c.ink} />
                  </Pressable>
                </>
              )}
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('Tylko trafienia (grep)', 'Matches only (grep)')}
                accessibilityState={{ selected: grepOnly }}
                onPress={() => setGrepOnly(v => !v)}
                hitSlop={4}
                style={[
                  styles.center,
                  {
                    width: 24,
                    height: 24,
                    borderRadius: 7,
                    backgroundColor: grepOnly ? c.tint : 'transparent',
                  },
                ]}>
                <Icon name={grepOnly ? 'funnel' : 'funnel-outline'} size={14} color={grepOnly ? c.accent : c.dim} />
              </Pressable>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('Wyczyść szukanie', 'Clear search')}
                onPress={() => {
                  setQuery('');
                  setGrepOnly(false);
                }}
                hitSlop={6}>
                <Icon name="close-circle" size={16} color={c.dim} />
              </Pressable>
            </>
          )}
        </View>
      )}

      <ScrollView
        ref={scrollRef}
        nestedScrollEnabled
        keyboardShouldPersistTaps="handled"
        style={{ maxHeight: 268 }}
        contentContainerStyle={{ gap: 7, paddingBottom: 2 }}>
        {visibleRows.length === 0 ? (
          <Txt muted style={{ fontSize: 12.5, textAlign: 'center', paddingVertical: 14 }}>
            {t(`Brak trafień dla „${query.trim()}”`, `No matches for “${query.trim()}”`)}
          </Txt>
        ) : (
          visibleRows.map(row => {
            const isActiveSeg = row.index === activeSegIndex;
            return (
              <View
                key={row.index}
                onLayout={e => {
                  segY.current.set(row.index, e.nativeEvent.layout.y);
                }}
                style={[
                  styles.row,
                  {
                    alignItems: 'flex-start',
                    gap: 8,
                    borderLeftWidth: isActiveSeg ? 2 : 0,
                    borderLeftColor: c.accent,
                    paddingLeft: isActiveSeg ? 6 : 0,
                  },
                ]}>
                {row.seg.timeSecs !== null && row.seg.timeLabel && (
                  onSeekTimestamp ? (
                    <Pressable
                      accessibilityRole="button"
                      accessibilityLabel={`${t('Przejdź do', 'Jump to')} ${row.seg.timeLabel}`}
                      onPress={() => onSeekTimestamp(row.seg.timeSecs!)}
                      style={({ pressed }) => ({
                        backgroundColor: c.tint,
                        paddingHorizontal: 6,
                        paddingVertical: 2,
                        borderRadius: 7,
                        marginTop: 2,
                        opacity: pressed ? 0.6 : 1,
                      })}>
                      <Txt
                        style={{
                          fontSize: 11,
                          fontWeight: '700',
                          color: c.accent,
                          fontVariant: ['tabular-nums'],
                        }}>
                        {row.seg.timeLabel}
                      </Txt>
                    </Pressable>
                  ) : (
                    <View
                      style={{
                        backgroundColor: c.paper,
                        borderWidth: StyleSheet.hairlineWidth,
                        borderColor: c.line,
                        paddingHorizontal: 6,
                        paddingVertical: 2,
                        borderRadius: 7,
                        marginTop: 2,
                      }}>
                      <Txt
                        muted
                        style={{
                          fontSize: 10.5,
                          fontWeight: '600',
                          fontVariant: ['tabular-nums'],
                        }}>
                        {row.seg.timeLabel}
                      </Txt>
                    </View>
                  )
                )}
                <HighlightedSegmentText
                  pieces={row.pieces}
                  matches={row.matches}
                  matchOffset={row.matchOffset}
                  activeMatch={clampedMatch}
                />
              </View>
            );
          })
        )}
      </ScrollView>

      <View
        style={{
          flexDirection: 'row',
          flexWrap: 'wrap',
          alignItems: 'center',
          gap: 6,
          marginTop: 8,
          paddingTop: 8,
          borderTopWidth: StyleSheet.hairlineWidth,
          borderTopColor: c.line,
        }}>
        {!searchOpen && (
          <ChipButton
            icon="search-outline"
            label={t('Szukaj', 'Grep')}
            onPress={() => {
              setSearchOpen(true);
              setTimeout(() => searchInputRef.current?.focus(), 60);
            }}
          />
        )}
        <ChipButton icon="share-outline" label={t('Udostępnij', 'Share')} onPress={shareTranscript} />
        {writable && onSetAudioPolicy && (
          <ChipButton
            icon={audioPolicy === 'keep' ? 'shield-checkmark-outline' : 'time-outline'}
            label={policyLabel(audioPolicy, t)}
            active={!!audioPolicy}
            onPress={() => onSetAudioPolicy(nextAudioPolicy(audioPolicy))}
          />
        )}
        {writable && onConvertAudioToText && (
          <ChipButton
            icon="document-text-outline"
            label={
              audioBytes
                ? `${t('Blok tekstu', 'Text block')} (−${formatBytes(audioBytes)})`
                : t('Blok tekstu', 'Text block')
            }
            accent
            onPress={confirmConvert}
          />
        )}
        {writable && onConvertAudioToText && (
          <ChipButton
            icon="create-outline"
            label={t('Zastąp tekstem', 'Replace with text')}
            accent
            onPress={confirmInsertText}
          />
        )}
        {onCollapse && (
          <View style={{ marginLeft: 'auto' }}>
            <ChipButton icon="chevron-up" label={t('Zwiń', 'Show less')} onPress={onCollapse} />
          </View>
        )}
      </View>
    </View>
  );
}

function ChipButton({
  icon,
  label,
  onPress,
  active,
  accent,
}: {
  icon: Parameters<typeof Icon>[0]['name'];
  label: string;
  onPress: () => void;
  active?: boolean;
  accent?: boolean;
}) {
  const { c } = useUI();
  const tinted = active || accent;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={onPress}
      style={({ pressed }) => [
        styles.row,
        {
          gap: 4,
          paddingHorizontal: 9,
          paddingVertical: 5,
          borderRadius: 10,
          backgroundColor: tinted ? c.tint : c.paper,
          borderWidth: StyleSheet.hairlineWidth,
          borderColor: tinted ? c.accent + '44' : c.line,
          opacity: pressed ? 0.65 : 1,
        },
      ]}>
      <Icon name={icon} size={13} color={tinted ? c.accent : c.dim} />
      <Txt style={{ fontSize: 11.5, fontWeight: '600', color: tinted ? c.accent : c.ink }}>{label}</Txt>
    </Pressable>
  );
}

function Wave({ progress = 0, peaks = [] }: { progress?: number; peaks?: number[] }) {
  const { c } = useUI();
  const bars = 34;
  const p = Math.max(0, Math.min(1, progress)) * bars;
  return (
    <View pointerEvents="none" style={[styles.row, { flex: 1, gap: 1.5, height: 34, overflow: 'hidden' }]}>
      {Array.from({ length: bars }, (_, i) => {
        const fill = Math.max(0, Math.min(1, p - i));
        return (
          <View
            key={i}
            style={{
              flex: 1,
              height: 3 + ((peaks[Math.floor((i * peaks.length) / bars)] ?? 0) / 255) * 23,
              borderRadius: 3,
              overflow: 'hidden',
              backgroundColor: c.dim + '66',
            }}>
            <View
              style={{
                position: 'absolute',
                left: 0,
                top: 0,
                bottom: 0,
                width: `${fill * 100}%`,
                backgroundColor: c.accent,
              }}
            />
          </View>
        );
      })}
    </View>
  );
}

function Player({
  file,
  peaks,
  seekRequest,
}: {
  file: Attachment;
  peaks?: number[];
  seekRequest?: SeekRequest;
}) {
  const { t, c } = useUI();
  const player = useAudioPlayer(null, { updateInterval: 50 });
  const status = useAudioPlayerStatus(player);
  const { select } = useContext(Playback);
  const [error, setError] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [scrub, setScrub] = useState<number>();
  const width = useRef(1);
  const appliedSeekSeq = useRef(0);

  useEffect(() => {
    let uri: string | undefined;
    try {
      uri = stageAudio(file).uri;
      player.replace({ uri });
      player.play();
    } catch {
      setError(true);
    }
    const timeout = setTimeout(() => {
      if (!player.isLoaded) setError(true);
    }, 10000);
    return () => {
      clearTimeout(timeout);
      removeCached(uri);
    };
  }, [file.data, file.mime, player]);

  useEffect(() => {
    if (!seekRequest || seekRequest.seq === appliedSeekSeq.current) return;
    if (!status.isLoaded && !(status.duration > 0)) return;
    appliedSeekSeq.current = seekRequest.seq;
    const target = status.duration > 0 ? Math.max(0, Math.min(status.duration, seekRequest.secs)) : Math.max(0, seekRequest.secs);
    void player.seekTo(target).then(() => player.play()).catch(() => {});
  }, [player, seekRequest, status.duration, status.isLoaded]);

  const seek = (seconds: number) =>
    player.seekTo(Math.max(0, Math.min(status.duration, seconds))).catch(() => setError(true));

  if (error) return <Button style={styles.grow} label={t('Błąd odtwarzania · zamknij', 'Playback error · close')} onPress={() => select()} />;

  return (
    <View style={[styles.row, styles.grow, { gap: 8 }]}>
      <Action
        icon={status.playing ? 'pause' : 'play'}
        color={c.paper}
        size={18}
        style={{ width: 39, height: 39, backgroundColor: c.ink }}
        label={status.playing ? t('Wstrzymaj', 'Pause') : t('Odtwórz', 'Play')}
        onPress={async () => {
          if (status.playing) player.pause();
          else {
            if (status.duration > 0 && status.currentTime >= status.duration - 0.1) await seek(0);
            player.play();
          }
        }}
      />
      <View
        style={styles.grow}
        accessible
        accessibilityRole="adjustable"
        accessibilityLabel={t('Pozycja', 'Position')}
        accessibilityActions={[{ name: 'increment' }, { name: 'decrement' }]}
        onAccessibilityAction={e => seek(status.currentTime + (e.nativeEvent.actionName === 'increment' ? 5 : -5))}
        onLayout={e => {
          width.current = e.nativeEvent.layout.width;
        }}
        onStartShouldSetResponder={() => true}
        onMoveShouldSetResponder={() => true}
        onResponderTerminationRequest={() => false}
        onResponderGrant={e => setScrub(Math.max(0, Math.min(1, e.nativeEvent.locationX / width.current)))}
        onResponderMove={e => setScrub(Math.max(0, Math.min(1, e.nativeEvent.locationX / width.current)))}
        onResponderRelease={() => {
          if (scrub !== undefined) seek(status.duration * scrub);
          setScrub(undefined);
        }}
        onResponderTerminate={() => setScrub(undefined)}>
        <Wave peaks={peaks} progress={scrub ?? status.currentTime / (status.duration || 1)} />
      </View>
      <Txt muted style={{ fontSize: 12, fontVariant: ['tabular-nums'] }}>
        {formatDuration(Math.max(0, status.duration - (scrub !== undefined ? scrub * status.duration : status.currentTime)))}
      </Txt>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={t(`Prędkość odtwarzania ${speed}×`, `Playback speed ${speed}×`)}
        hitSlop={5}
        style={[styles.center, { minHeight: 40 }]}
        onPress={() => {
          const next = speed === 2 ? 1 : speed + 0.5;
          player.setPlaybackRate(next);
          setSpeed(next);
        }}>
        <Txt muted style={{ fontSize: 12, fontWeight: '600' }}>{speed}×</Txt>
      </Pressable>
    </View>
  );
}

export function Voice({
  file,
  title,
  peaks,
  transcript,
  noteId,
  media,
  noteModified,
  writable,
  wake,
  onConvertAudioToText,
  onSetAudioPolicy,
}: {
  file: Attachment;
  title: string;
  peaks?: number[];
  transcript?: string;
  noteId?: string;
  media?: Media;
  noteModified?: number;
  writable?: boolean;
  wake?: () => void;
  onConvertAudioToText?: (plain?: boolean) => void;
  onSetAudioPolicy?: (policy: AudioPolicy | null) => void;
}) {
  const { c, t, language, audioCleanupDays, audioCleanupMinMb } = useUI();
  const id = useId();
  const { active, select } = useContext(Playback);
  const [open, setOpen] = useState(false);
  const [localTranscript, setLocalTranscript] = useState(transcript ?? '');
  const [partialText, setPartialText] = useState('');
  const [progress, setProgress] = useState<number | null>(null);
  const [whisper, setWhisper] = useState<WhisperStatus>({ kind: 'idle' });
  const [seekRequest, setSeekRequest] = useState<SeekRequest | undefined>();
  const seekSeq = useRef(0);

  useEffect(() => {
    if (transcript) {
      setLocalTranscript(transcript);
      setPartialText('');
      setProgress(null);
    }
  }, [transcript]);

  useEffect(() => {
    if (!noteId || !media) return;
    const unsubStatus = onWhisperStatus(status => {
      setWhisper(status);
      if (status.kind === 'idle' || status.kind === 'error') {
        setProgress(null);
        setPartialText('');
      }
    });
    const unsubText = onWhisperTranscript((nid, mid, text) => {
      if (nid === noteId && mid === media.id) {
        setLocalTranscript(text);
        setPartialText('');
        setProgress(null);
      }
    });
    const unsubProgress = onWhisperProgress((nid, mid, pct, partial) => {
      if (nid === noteId && mid === media.id) {
        setProgress(pct);
        if (partial) setPartialText(partial);
      }
    });
    return () => {
      unsubStatus();
      unsubText();
      unsubProgress();
    };
  }, [noteId, media]);

    const effectiveText = (localTranscript || transcript || '').trim();
  const audioBytes = useMemo(() => (media ? mediaBytes([media]) : Math.round((file.data.length * 3) / 4)), [file.data.length, media]);
  const cleanupDays = useMemo(
    () => effectiveCleanupDays(media?.audioPolicy, audioCleanupDays, audioCleanupMinMb, audioBytes),
    [audioBytes, audioCleanupDays, audioCleanupMinMb, media?.audioPolicy],
  );
  const daysLeft = useMemo(
    () => (cleanupDays !== null ? daysUntilCleanup(media?.recordedAt, noteModified, cleanupDays) : null),
    [cleanupDays, media?.recordedAt, noteModified],
  );

  const isHeavyAudio = audioBytes >= 1.5 * 1024 * 1024 || (media?.durationSecs ?? 0) >= 180;
  const showDecisionPrompt =
    Boolean(writable && effectiveText && isHeavyAudio && !media?.audioPolicy && onConvertAudioToText && onSetAudioPolicy);

  const handleSeekTimestamp = useCallback(
    (secs: number) => {
      wake?.();
      select(id);
      seekSeq.current += 1;
      setSeekRequest({ secs, seq: seekSeq.current });
    },
    [id, select, wake],
  );

  const defaultTitle = t('Głosówka', 'Voice note');
  const sizeLabel = formatBytes(audioBytes);
  const durationLabel = media?.durationSecs ? formatDuration(media.durationSecs) : sizeLabel;
  const caption = title === 'Głosówka' || title === 'Voice note' ? '' : title;
  let policy = '';
  if (daysLeft !== null && effectiveText) {
    policy = daysLeft === 0 ? t('→ tekst wkrótce', '→ text soon') : t(`→ tekst za ${daysLeft}d`, `→ text in ${daysLeft}d`);
  } else if (media?.audioPolicy === 'keep') {
    policy = t('Zachowane', 'Kept');
  }

  const isTranscribingThis = progress !== null && !effectiveText;

  return (
    <View
      style={{
        backgroundColor: c.wash,
        width: '100%',
        maxWidth: open ? undefined : 350,
        borderRadius: 28,
        paddingLeft: 9,
        paddingRight: 13,
        paddingVertical: 9,
      }}>
      {!!(caption || policy) && <Txt numberOfLines={1} muted
        style={{ fontSize: 12, paddingHorizontal: 6, paddingBottom: 4 }}>{[caption, policy].filter(Boolean).join(' · ')}</Txt>}
      <View style={[styles.row, { gap: 8 }]}>
        {active === id ? <Player file={file} peaks={peaks} seekRequest={seekRequest} /> :
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`${t('Odtwórz', 'Play')}: ${caption || defaultTitle}, ${durationLabel}`}
            onPress={() => { wake?.(); select(id); }}
            style={[styles.row, styles.grow, { gap: 10, minHeight: 39 }]}>
            <View style={[styles.center, { width: 39, height: 39, borderRadius: 20, backgroundColor: c.ink }]}>
              <Icon name="play" color={c.paper} size={17} />
            </View>
            <Wave peaks={peaks} />
            <Txt muted style={{ fontSize: 12, fontVariant: ['tabular-nums'] }}>{durationLabel}</Txt>
          </Pressable>}
        {(!!media || !!effectiveText) && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('Transkrypcja', 'Transcript')}
            accessibilityState={{ expanded: open }}
            onPress={() => {
              const next = !open;
              setOpen(next);
              if (next && !effectiveText && noteId && media) {
                requestNoteTranscription(noteId, media, language, true);
              }
            }}
            style={({ pressed }) => [
              styles.center,
              {
                width: 26,
                height: 39,
                borderRadius: 18,
                backgroundColor: open ? c.tint : undefined,
                opacity: pressed ? 0.65 : 1,
              },
            ]}>
            {isTranscribingThis ? (
              <ActivityIndicator size="small" color={c.accent} style={{ transform: [{ scale: 0.7 }] }} />
            ) : (
              <Icon
                name="chatbox-ellipses-outline"
                size={16}
                color={open ? c.accent : effectiveText ? c.ink : c.dim}
              />
            )}
          </Pressable>
        )}
      </View>

      {isTranscribingThis && (
        <View style={{ paddingHorizontal: 6, marginTop: 2, marginBottom: 4, gap: 4 }}>
          <View style={{ height: 3, borderRadius: 2, backgroundColor: c.tint, overflow: 'hidden' }}>
            <View
              style={{
                height: 3,
                borderRadius: 2,
                backgroundColor: c.accent,
                width: `${Math.max(4, Math.min(100, Math.round(progress)))}%`,
              }}
            />
          </View>
          <Txt muted style={{ fontSize: 11, fontVariant: ['tabular-nums'] }}>
            {t(`Transkrypcja długiego nagrania · ${Math.round(progress)}%`, `Transcribing long recording · ${Math.round(progress)}%`)}
          </Txt>
        </View>
      )}

      {showDecisionPrompt && (
        <View
          style={{
            marginTop: 6,
            padding: 9,
            borderRadius: 12,
            backgroundColor: c.paper,
            borderWidth: StyleSheet.hairlineWidth,
            borderColor: c.line,
            gap: 7,
          }}>
          <Txt style={{ fontSize: 12, fontWeight: '600' }}>
            {t(
              `Długie nagranie (${formatBytes(audioBytes)}) — zachować audio czy zamienić na tekst?`,
              `Long recording (${formatBytes(audioBytes)}) — keep audio or convert to text?`,
            )}
          </Txt>
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 6 }}>
            <ChipButton
              icon="document-text-outline"
              label={t('Blok tekstu', 'Text block')}
              accent
              onPress={() => {
                Alert.alert(
                  t('Zamienić głosówkę na blok tekstu?', 'Convert voice note to text block?'),
                  t(
                    `Nagranie audio (${formatBytes(audioBytes)}) zostanie usunięte, a transkrypcja pozostanie jako zwijany blok tekstu.`,
                    `Audio (${formatBytes(audioBytes)}) will be removed while keeping the transcript as a collapsible text block.`,
                  ),
                  [
                    { text: t('Anuluj', 'Cancel'), style: 'cancel' },
                    { text: t('Zamień na tekst', 'Convert to text'), style: 'destructive', onPress: () => onConvertAudioToText?.() },
                  ],
                );
              }}
            />
            <ChipButton
              icon="time-outline"
              label={t('Auto 30d', 'Auto 30d')}
              onPress={() => onSetAudioPolicy?.('auto30')}
            />
            <ChipButton
              icon="shield-checkmark-outline"
              label={t('Zachowaj', 'Keep')}
              onPress={() => onSetAudioPolicy?.('keep')}
            />
          </View>
        </View>
      )}

      {open && (
        <View style={{ paddingHorizontal: 4 }}>
          {effectiveText ? (
            <TranscriptDrawer
              transcript={effectiveText}
              title={title}
              onSeekTimestamp={handleSeekTimestamp}
              writable={writable}
              audioBytes={audioBytes}
              audioPolicy={media?.audioPolicy}
              onConvertAudioToText={onConvertAudioToText}
              onSetAudioPolicy={onSetAudioPolicy}
            />
          ) : partialText ? (
            <View style={{ marginTop: 6, paddingTop: 8, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line }}>
              <Txt muted style={{ fontSize: 11.5, marginBottom: 6 }}>
                {t('Podgląd na żywo (trwa transkrypcja)…', 'Live preview (transcribing)…')}
              </Txt>
              <ScrollView nestedScrollEnabled style={{ maxHeight: 180 }}>
                <Txt style={{ fontSize: 13, lineHeight: 19.5 }}>{partialText}</Txt>
              </ScrollView>
            </View>
          ) : !noteId ? (
            <Txt muted style={{ fontSize: 12.5, paddingTop: 8 }}>
              {t('Zapisz notatkę, aby wykonać transkrypcję.', 'Save note to transcribe this recording.')}
            </Txt>
          ) : whisper.kind === 'error' ? (
            <View style={[styles.row, { paddingTop: 8, justifyContent: 'space-between' }]}>
              <Txt style={{ fontSize: 12.5, color: c.accent, flex: 1 }}>{whisper.message}</Txt>
              {media && (
                <ChipButton
                  icon="refresh"
                  label={t('Ponów', 'Retry')}
                  onPress={() => requestNoteTranscription(noteId, media, language, true)}
                />
              )}
            </View>
          ) : (
            <View style={[styles.row, { paddingTop: 8, gap: 8 }]}>
              <ActivityIndicator size="small" color={c.accent} />
              <Txt muted style={{ fontSize: 12.5, flex: 1 }}>
                {whisper.kind === 'downloading'
                  ? whisper.detail
                  : whisper.kind === 'transcribing'
                    ? whisper.detail
                    : t('Transkrybowanie głosówki (Whisper)…', 'Transcribing voice note (Whisper)…')}
              </Txt>
            </View>
          )}
        </View>
      )}
    </View>
  );
}

export function TranscriptBlock({ block, compact }: { block: Media; compact?: boolean }) {
  const { c, t, language } = useUI();
  const [open, setOpen] = useState(false);
  const [searchIntent, setSearchIntent] = useState(false);
  const transcript = (block.transcript ?? '').trim();
  const words = useMemo(() => wordCount(transcript), [transcript]);
  const excerpt = useMemo(
    () => previewExcerpt(transcript, language, compact ? 130 : 210),
    [compact, language, transcript],
  );

  if (!transcript) return null;

  const metaParts: string[] = [t('Blok tekstu', 'Text block')];
  if (block.durationSecs && block.durationSecs > 0) metaParts.push(formatDuration(block.durationSecs));
  if (words > 0) {
    metaParts.push(
      language === 'pl'
        ? `${words} ${words === 1 ? 'słowo' : words % 10 >= 2 && words % 10 <= 4 && (words % 100 < 10 || words % 100 >= 20) ? 'słowa' : 'słów'}`
        : `${words} ${words === 1 ? 'word' : 'words'}`,
    );
  }

  return (
    <View
      style={{
        backgroundColor: c.wash,
        borderRadius: 16,
        borderWidth: StyleSheet.hairlineWidth,
        borderColor: c.line,
        paddingHorizontal: 12,
        paddingVertical: 10,
      }}>
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ expanded: open }}
        onPress={() => {
          setOpen(v => {
            if (v) setSearchIntent(false);
            return !v;
          });
        }}
        style={[styles.row, { gap: 10 }]}>
        <View
          style={[
            styles.center,
            {
              width: 34,
              height: 34,
              borderRadius: 11,
              backgroundColor: c.tint,
            },
          ]}>
          <Icon name="document-text-outline" size={18} color={c.accent} />
        </View>
        <View style={styles.grow}>
          <Txt numberOfLines={1} style={{ fontSize: 14.5, fontWeight: '600' }}>
            {block.title || t('Transkrypcja', 'Transcript')}
          </Txt>
          <Txt muted numberOfLines={1} style={{ fontSize: 11.5, marginTop: 1, fontVariant: ['tabular-nums'] }}>
            {metaParts.join(' · ')}
          </Txt>
        </View>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t('Szukaj w tekście', 'Search text')}
          onPress={e => {
            e.stopPropagation();
            setOpen(true);
            setSearchIntent(true);
          }}
          style={({ pressed }) => [
            styles.center,
            {
              width: 30,
              height: 30,
              borderRadius: 10,
              backgroundColor: open && searchIntent ? c.tint : c.paper,
              opacity: pressed ? 0.6 : 1,
            },
          ]}>
          <Icon name="search-outline" size={15} color={open && searchIntent ? c.accent : c.dim} />
        </Pressable>
        <Icon name={open ? 'chevron-up' : 'chevron-down'} size={17} color={c.dim} />
      </Pressable>

      {!open ? (
        <Pressable
          accessibilityRole="button"
          onPress={() => setOpen(true)}
          style={{ marginTop: 8, gap: 4 }}>
          <Txt muted numberOfLines={compact ? 2 : 3} style={{ fontSize: 13.5, lineHeight: 19.5 }}>
            {excerpt}
          </Txt>
          <View style={[styles.row, { gap: 4, marginTop: 2 }]}>
            <Txt style={{ fontSize: 12.5, fontWeight: '600', color: c.accent }}>
              {t('Pokaż więcej', 'Show more')}
            </Txt>
            <Icon name="chevron-down" size={13} color={c.accent} />
          </View>
        </Pressable>
      ) : (
        <TranscriptDrawer
          transcript={transcript}
          title={block.title}
          initialSearchOpen={searchIntent}
          onCollapse={() => {
            setOpen(false);
            setSearchIntent(false);
          }}
        />
      )}
    </View>
  );
}
