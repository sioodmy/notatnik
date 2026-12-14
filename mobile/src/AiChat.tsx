import {
  RecordingPresets,
  requestRecordingPermissionsAsync,
  setAudioModeAsync,
  useAudioRecorder,
  useAudioRecorderState,
} from 'expo-audio';
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  Animated,
  AppState,
  FlatList,
  Image,
  KeyboardAvoidingView,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import { Voice } from './Audio';
import {
  getAiStatus,
  onAiStatus,
  runAgentTurn,
  stopAiGeneration,
  warmupAi,
  type AgentWidget,
  type AiRuntimeStatus,
  type HistoryTurn,
} from './aiRuntime';
import { removeCached } from './files';
import type { ShowStory } from './Media';
import type { Book, Media, Note } from './model';
import {
  speakWithPiper,
  stopPiperPlayback,
  warmupPiper,
  type PiperStatus,
} from './piperRuntime';
import { Sputnik3D, SputnikIcon, type SputnikPhase } from './Sputnik3D';
import { Action, Icon, Txt, styles, useUI } from './ui';
import { onWhisperStatus, transcribeAudioFile, type WhisperStatus } from './whisperRuntime';

type ToolUi = {
  id: string;
  name: string;
  label: string;
  summary: string;
  running: boolean;
  ok: boolean;
};

type ChatMessage = {
  id: number;
  role: 'user' | 'assistant';
  text: string;
  thinking: string;
  thinkingMs?: number;
  thinkingExpanded?: boolean;
  tools: ToolUi[];
  toolsExpanded?: boolean;
  widgets: AgentWidget[];
  streaming: boolean;
  error?: string;
  voiceTurn?: boolean;
};

/** Smooth native-driver 3-dot wave thinking indicator (minimalist, zero AI slop). */
function ThinkingDots({ color }: { color: string }) {
  const anims = useRef([0, 1, 2].map(() => new Animated.Value(0))).current;
  useEffect(() => {
    const loops = anims.map((val, i) =>
      Animated.loop(
        Animated.sequence([
          Animated.delay(i * 150),
          Animated.timing(val, { toValue: 1, duration: 420, useNativeDriver: true }),
          Animated.timing(val, { toValue: 0, duration: 420, useNativeDriver: true }),
          Animated.delay((2 - i) * 150),
        ]),
      ),
    );
    loops.forEach(l => l.start());
    return () => loops.forEach(l => l.stop());
  }, [anims]);
  return (
    <View style={[styles.row, { gap: 4 }]}>
      {anims.map((val, i) => (
        <Animated.View
          key={i}
          style={{
            width: 5,
            height: 5,
            borderRadius: 3,
            backgroundColor: color,
            opacity: val.interpolate({ inputRange: [0, 1], outputRange: [0.28, 0.95] }),
            transform: [{ scale: val.interpolate({ inputRange: [0, 1], outputRange: [0.85, 1.18] }) }],
          }}
        />
      ))}
    </View>
  );
}

/** Clean, lightweight Markdown renderer for Gemma 3 1B replies. */
function MarkdownText({ text }: { text: string }) {
  const { c } = useUI();
  const blocks: { kind: 'p' | 'h' | 'li' | 'quote' | 'code'; content: string; marker?: string }[] = [];
  const lines = text.split('\n');
  let inCode = false;
  let codeLines: string[] = [];

  for (const raw of lines) {
    const trimmed = raw.trim();
    if (trimmed.startsWith('```')) {
      if (inCode) {
        blocks.push({ kind: 'code', content: codeLines.join('\n') });
        codeLines = [];
      }
      inCode = !inCode;
      continue;
    }
    if (inCode) {
      codeLines.push(raw);
      continue;
    }
    if (!trimmed) continue;
    if (/^#{1,3}\s+/.test(trimmed)) {
      blocks.push({ kind: 'h', content: trimmed.replace(/^#{1,3}\s+/, '') });
    } else if (/^>\s*/.test(trimmed)) {
      blocks.push({ kind: 'quote', content: trimmed.replace(/^>\s*/, '') });
    } else if (/^[-*•]\s+/.test(trimmed)) {
      blocks.push({ kind: 'li', marker: '•', content: trimmed.replace(/^[-*•]\s+/, '') });
    } else if (/^\d+\.\s+/.test(trimmed)) {
      const m = /^(\d+\.)\s+(.*)$/.exec(trimmed);
      if (m) blocks.push({ kind: 'li', marker: m[1], content: m[2] });
    } else {
      blocks.push({ kind: 'p', content: trimmed });
    }
  }
  if (inCode && codeLines.length) {
    blocks.push({ kind: 'code', content: codeLines.join('\n') });
  }

  const renderInline = (src: string, boldBase = false) => {
    const parts: { text: string; bold?: boolean; italic?: boolean; code?: boolean; strike?: boolean }[] = [];
    const re = /(\*\*[^*]+\*\*|~~[^~]+~~|`[^`]+`|\*[^*]+\*)/g;
    let last = 0;
    let m: RegExpExecArray | null;
    while ((m = re.exec(src)) !== null) {
      if (m.index > last) parts.push({ text: src.slice(last, m.index) });
      const tok = m[0];
      if (tok.startsWith('**')) parts.push({ text: tok.slice(2, -2), bold: true });
      else if (tok.startsWith('~~')) parts.push({ text: tok.slice(2, -2), strike: true });
      else if (tok.startsWith('`')) parts.push({ text: tok.slice(1, -1), code: true });
      else if (tok.startsWith('*')) parts.push({ text: tok.slice(1, -1), italic: true });
      last = m.index + tok.length;
    }
    if (last < src.length) parts.push({ text: src.slice(last) });
    return parts.map((p, i) => (
      <Text
        key={i}
        style={{
          color: c.ink,
          fontWeight: boldBase || p.bold ? '600' : '400',
          fontStyle: p.italic ? 'italic' : 'normal',
          textDecorationLine: p.strike ? 'line-through' : 'none',
          backgroundColor: p.code ? c.wash : undefined,
          fontFamily: p.code ? Platform.select({ ios: 'Menlo', android: 'monospace' }) : undefined,
          fontSize: p.code ? 14 : undefined,
        }}>
        {p.code ? ` ${p.text} ` : p.text}
      </Text>
    ));
  };

  return (
    <View style={{ gap: 6 }}>
      {blocks.map((b, i) => {
        if (b.kind === 'code') {
          return (
            <View
              key={i}
              style={{
                backgroundColor: c.wash,
                borderRadius: 12,
                borderWidth: StyleSheet.hairlineWidth,
                borderColor: c.line,
                paddingHorizontal: 12,
                paddingVertical: 9,
              }}>
              <Txt
                selectable
                style={{
                  fontFamily: Platform.select({ ios: 'Menlo', android: 'monospace' }),
                  fontSize: 13,
                  lineHeight: 19,
                }}>
                {b.content}
              </Txt>
            </View>
          );
        }
        if (b.kind === 'h') {
          return (
            <Txt key={i} style={{ fontSize: 17, lineHeight: 24, fontWeight: '600', marginTop: 4 }}>
              {renderInline(b.content, true)}
            </Txt>
          );
        }
        if (b.kind === 'quote') {
          return (
            <View key={i} style={{ borderLeftWidth: 2, borderLeftColor: c.line, paddingLeft: 10 }}>
              <Txt muted style={{ fontSize: 15, lineHeight: 22 }}>
                {renderInline(b.content)}
              </Txt>
            </View>
          );
        }
        if (b.kind === 'li') {
          return (
            <View key={i} style={[styles.row, { alignItems: 'flex-start', gap: 6 }]}>
              <Txt muted style={{ width: 18, fontSize: 15, lineHeight: 23 }}>{b.marker}</Txt>
              <Txt style={[styles.grow, { fontSize: 15.5, lineHeight: 23 }]}>{renderInline(b.content)}</Txt>
            </View>
          );
        }
        return (
          <Txt key={i} style={{ fontSize: 15.5, lineHeight: 23.5 }}>
            {renderInline(b.content)}
          </Txt>
        );
      })}
    </View>
  );
}

export function AiChat({
  notes,
  book,
  openNote,
  showStory,
  onMutated,
}: {
  notes: Note[];
  book?: Book;
  openNote: (note: Note, line?: number) => void;
  showStory: ShowStory;
  onMutated: () => Promise<void>;
}) {
  const { t, c, language, theme, reduced } = useUI();
  const dark = theme === 'dark';
  const en = language === 'en';

  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [input, setInput] = useState('');
  const [scopeBook, setScopeBook] = useState(false);
  const [aiStatus, setAiStatus] = useState<AiRuntimeStatus>(getAiStatus);
  const [piperStatus, setPiperStatus] = useState<PiperStatus>({ kind: 'idle' });
  const [whisperStatus, setWhisperStatus] = useState<WhisperStatus>({ kind: 'idle' });
  const [generating, setGenerating] = useState(false);

  // Sputnik 3D Voice Assistant state
  const [voiceOpen, setVoiceOpen] = useState(false);
  const [voiceMuted, setVoiceMuted] = useState(false);
  const [voiceListening, setVoiceListening] = useState(false);
  const [voiceTranscribing, setVoiceTranscribing] = useState(false);
  const [voiceLevel, setVoiceLevel] = useState(0);
  const [voiceLastUser, setVoiceLastUser] = useState('');
  const [voiceError, setVoiceError] = useState('');

  const nextId = useRef(1);
  const listRef = useRef<FlatList<ChatMessage>>(null);
  const messagesRef = useRef<ChatMessage[]>([]);
  messagesRef.current = messages;
  const voiceOpenRef = useRef(false);
  voiceOpenRef.current = voiceOpen;
  const voiceMutedRef = useRef(false);
  voiceMutedRef.current = voiceMuted;

  // Audio recorder for Sputnik voice mode with live metering + auto-VAD
  const recorder = useAudioRecorder({
    ...RecordingPresets.HIGH_QUALITY,
    numberOfChannels: 1,
    sampleRate: 16000,
    bitRate: 32000,
    isMeteringEnabled: true,
  });
  const recState = useAudioRecorderState(recorder, 70);
  const recPrepared = useRef(false);
  const heardSpeech = useRef(false);
  const silentTicks = useRef(0);
  const finishingVoice = useRef(false);

  useEffect(() => {
    const u1 = onAiStatus(setAiStatus);
    const u2 = onWhisperStatus(setWhisperStatus);
    warmupAi(en);
    return () => {
      u1();
      u2();
      stopPiperPlayback();
    };
  }, [en]);

  const releaseRecorder = useCallback(async () => {
    let uri: string | null = null;
    try { uri = recorder.uri; } catch { /* ignore */ }
    if (recPrepared.current) {
      recPrepared.current = false;
      try { await recorder.stop(); } catch { /* ignore */ }
    }
    await setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(() => {});
    return uri;
  }, [recorder]);

  const sendPrompt = useCallback(async (rawText: string, voiceMode: boolean) => {
    const prompt = rawText.trim();
    if (!prompt || generating) return;
    if (voiceMode) {
      setVoiceLastUser(prompt);
      setVoiceError('');
    } else {
      setInput('');
    }

    const userId = nextId.current++;
    const assistantId = nextId.current++;
    const thinkStart = Date.now();
    const userMsg: ChatMessage = {
      id: userId,
      role: 'user',
      text: prompt,
      thinking: '',
      tools: [],
      widgets: [],
      streaming: false,
      voiceTurn: voiceMode,
    };
    const assistantMsg: ChatMessage = {
      id: assistantId,
      role: 'assistant',
      text: '',
      thinking: '',
      tools: [],
      widgets: [],
      streaming: true,
      voiceTurn: voiceMode,
    };

    const history: HistoryTurn[] = [
      ...messagesRef.current.filter(m => !m.streaming && m.text.trim()).map(m => ({ role: m.role, content: m.text })),
      { role: 'user', content: prompt },
    ];
    setMessages(prev => [...prev, userMsg, assistantMsg]);
    setGenerating(true);

    let firstTextSeen = false;
    try {
      const answer = await runAgentTurn({
        history,
        scopeBookId: scopeBook ? book?.id : undefined,
        scopeBookName: scopeBook ? book?.name : undefined,
        language,
        voiceMode,
        callbacks: {
          onStatus: setAiStatus,
          onThinkingDelta: delta => {
            setMessages(prev =>
              prev.map(m => (m.id === assistantId ? { ...m, thinking: m.thinking + delta } : m)),
            );
          },
          onTextDelta: delta => {
            const ms = !firstTextSeen ? Date.now() - thinkStart : undefined;
            firstTextSeen = true;
            setMessages(prev =>
              prev.map(m =>
                m.id === assistantId
                  ? { ...m, text: m.text + delta, thinkingMs: m.thinkingMs ?? ms }
                  : m,
              ),
            );
          },
          onToolStart: (callId, name, label) => {
            setMessages(prev =>
              prev.map(m =>
                m.id === assistantId
                  ? { ...m, tools: [...m.tools, { id: callId, name, label, summary: '', running: true, ok: true }] }
                  : m,
              ),
            );
          },
          onToolDone: (callId, summary, ok, widgets, mutated) => {
            setMessages(prev =>
              prev.map(m =>
                m.id === assistantId
                  ? {
                      ...m,
                      tools: m.tools.map(tl => (tl.id === callId ? { ...tl, running: false, ok, summary } : tl)),
                      widgets: widgets.length ? [...m.widgets, ...widgets] : m.widgets,
                    }
                  : m,
              ),
            );
            if (mutated) void onMutated();
          },
        },
      });

      setMessages(prev =>
        prev.map(m =>
          m.id === assistantId
            ? { ...m, streaming: false, thinkingMs: m.thinkingMs ?? (m.thinking ? Date.now() - thinkStart : undefined) }
            : m,
        ),
      );
      setGenerating(false);

      if (voiceMode && voiceOpenRef.current && !voiceMutedRef.current && answer.trim()) {
        await speakWithPiper(answer, language, {
          onStatus: setPiperStatus,
          onLevel: setVoiceLevel,
        });
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setMessages(prev =>
        prev.map(m => (m.id === assistantId ? { ...m, streaming: false, error: msg } : m)),
      );
      setGenerating(false);
      if (voiceMode) setVoiceError(msg);
    }
  }, [generating, scopeBook, book?.id, book?.name, language, onMutated]);

  const finishVoiceListening = useCallback(async () => {
    if (finishingVoice.current || !recPrepared.current) return;
    finishingVoice.current = true;
    setVoiceListening(false);
    setVoiceLevel(0);
    setVoiceTranscribing(true);
    try {
      const uri = await releaseRecorder();
      if (!uri) {
        setVoiceError(t('Brak nagrania z mikrofonu.', 'No microphone audio captured.'));
        return;
      }
      const text = await transcribeAudioFile(uri, 'audio/mp4', language);
      removeCached(uri);
      if (!text.trim()) {
        setVoiceError(t('Nie usłyszałem słów — dotknij Sputnika i spróbuj ponownie.', 'Didn’t catch any speech — tap Sputnik to try again.'));
        return;
      }
      if (voiceOpenRef.current) {
        void sendPrompt(text, true);
      }
    } catch (err) {
      setVoiceError(err instanceof Error ? err.message : String(err));
    } finally {
      setVoiceTranscribing(false);
      finishingVoice.current = false;
    }
  }, [releaseRecorder, language, sendPrompt, t]);

  const startVoiceListening = useCallback(async () => {
    stopPiperPlayback();
    stopAiGeneration();
    setGenerating(false);
    setVoiceError('');
    setVoiceTranscribing(false);
    heardSpeech.current = false;
    silentTicks.current = 0;

    try {
      const perm = await requestRecordingPermissionsAsync();
      if (!perm.granted) {
        setVoiceError(t('Brak uprawnień do mikrofonu.', 'Microphone permission is required.'));
        return;
      }
      await setAudioModeAsync({ allowsRecording: true, playsInSilentMode: true });
      await recorder.prepareToRecordAsync();
      recPrepared.current = true;
      recorder.record();
      setVoiceListening(true);
    } catch {
      await releaseRecorder();
      setVoiceError(t('Nie udało się uruchomić mikrofonu.', 'Could not start microphone.'));
    }
  }, [recorder, releaseRecorder, t]);

  // Live microphone metering -> drives Sputnik 3D ripples + auto-VAD silence stop
  useEffect(() => {
    if (!voiceListening || !recState.isRecording) return;
    if (recState.metering !== undefined) {
      const linear = Math.min(1, Math.max(0, 10 ** (recState.metering / 20) * 2.2));
      setVoiceLevel(linear);
      if (linear > 0.14) {
        heardSpeech.current = true;
        silentTicks.current = 0;
      } else if (heardSpeech.current && recState.durationMillis >= 800) {
        silentTicks.current += 1;
        if (silentTicks.current >= 21) {
          void finishVoiceListening();
        }
      }
    }
    if (recState.durationMillis >= 45_000) {
      void finishVoiceListening();
    }
  }, [voiceListening, recState.isRecording, recState.metering, recState.durationMillis, finishVoiceListening]);

  // Clean up recorder/playback when app backgrounds
  useEffect(() => {
    const sub = AppState.addEventListener('change', state => {
      if (state === 'background') {
        stopPiperPlayback();
        if (recPrepared.current) void releaseRecorder().then(removeCached);
        setVoiceListening(false);
      }
    });
    return () => sub.remove();
  }, [releaseRecorder]);

  const openSputnik = useCallback(() => {
    setVoiceOpen(true);
    setVoiceError('');
    warmupAi(en);
    void warmupPiper(language, setPiperStatus);
    void startVoiceListening();
  }, [en, language, startVoiceListening]);

  const closeSputnik = useCallback(() => {
    setVoiceOpen(false);
    setVoiceListening(false);
    setVoiceTranscribing(false);
    setVoiceLevel(0);
    stopPiperPlayback();
    void releaseRecorder().then(removeCached);
  }, [releaseRecorder]);

  const handleSputnikTap = useCallback(() => {
    if (voiceListening) {
      void finishVoiceListening();
    } else {
      void startVoiceListening();
    }
  }, [voiceListening, finishVoiceListening, startVoiceListening]);

  const findLiveMedia = (noteId: string, mediaId?: string): { note?: Note; media?: Media } => {
    const note = notes.find(n => n.id === noteId);
    const media = mediaId ? note?.media.find(m => m.id === mediaId) : undefined;
    return { note, media };
  };

  const renderWidget = (w: AgentWidget, key: string) => {
    if (w.kind === 'album') {
      const { media } = findLiveMedia(w.noteId, w.mediaId);
      const photos = media?.files ?? [];
      const count = photos.length || w.photoCount || 0;
      return (
        <View
          key={key}
          style={{
            backgroundColor: c.wash,
            borderRadius: 16,
            borderWidth: StyleSheet.hairlineWidth,
            borderColor: c.line,
            padding: 10,
            gap: 8,
          }}>
          {photos.length > 0 && (
            <View style={[styles.row, { gap: 5 }]}>
              {photos.slice(0, 3).map((file, i) => (
                <Pressable
                  key={i}
                  style={{ flex: 1 }}
                  onPress={() => {
                    if (media) {
                      closeSputnik();
                      showStory(media, i);
                    }
                  }}>
                  <Image
                    resizeMethod="resize"
                    source={{
                      uri: file.preview
                        ? `data:image/jpeg;base64,${file.preview}`
                        : `data:${file.mime};base64,${file.data}`,
                    }}
                    style={{ width: '100%', height: 104, borderRadius: 10 }}
                  />
                  {i === 2 && photos.length > 3 && (
                    <View
                      style={[
                        StyleSheet.absoluteFill,
                        styles.center,
                        { backgroundColor: '#0006', borderRadius: 10 },
                      ]}>
                      <Txt style={{ color: '#fff', fontWeight: '700', fontSize: 16 }}>
                        +{photos.length - 3}
                      </Txt>
                    </View>
                  )}
                </Pressable>
              ))}
            </View>
          )}
          <Pressable
            onPress={() => {
              if (media) {
                closeSputnik();
                showStory(media, 0);
              }
            }}
            style={[styles.row, { justifyContent: 'space-between' }]}>
            <View style={styles.grow}>
              <Txt numberOfLines={1} style={{ fontWeight: '600', fontSize: 14 }}>
                {w.title || 'Album'}
              </Txt>
              <Txt muted style={styles.small}>
                {w.noteTitle ? `${w.noteTitle} · ` : ''}
                {count} {count === 1 ? t('zdjęcie', 'photo') : t('zdjęć', 'photos')}
              </Txt>
            </View>
            <Icon name="chevron-forward" size={16} color={c.dim} />
          </Pressable>
        </View>
      );
    }

    if (w.kind === 'pdf') {
      const { media } = findLiveMedia(w.noteId, w.mediaId);
      const preview = media?.files[0]?.preview;
      const page = Math.max(1, w.page ?? 1);
      const pages = Math.max(1, w.pages ?? media?.pages ?? 1);
      return (
        <Pressable
          key={key}
          onPress={() => {
            if (media) {
              closeSputnik();
              showStory(media, page - 1);
            }
          }}
          style={[
            styles.row,
            {
              backgroundColor: c.wash,
              borderRadius: 14,
              borderWidth: StyleSheet.hairlineWidth,
              borderColor: c.line,
              padding: 10,
              gap: 10,
            },
          ]}>
          {preview ? (
            <Image
              source={{ uri: `data:image/jpeg;base64,${preview}` }}
              style={{ width: 42, height: 56, borderRadius: 6, backgroundColor: '#fff' }}
            />
          ) : (
            <View
              style={[
                styles.center,
                {
                  width: 42,
                  height: 56,
                  borderRadius: 6,
                  backgroundColor: c.paper,
                  borderWidth: StyleSheet.hairlineWidth,
                  borderColor: c.line,
                },
              ]}>
              <Icon name="document-text-outline" size={20} color={c.accent} />
            </View>
          )}
          <View style={[styles.grow, { gap: 2 }]}>
            <View style={[styles.row, { gap: 6 }]}>
              <Txt numberOfLines={1} style={[styles.grow, { fontWeight: '600', fontSize: 14 }]}>
                {w.title || t('Dokument PDF', 'PDF document')}
              </Txt>
              <View
                style={{
                  paddingHorizontal: 7,
                  paddingVertical: 2,
                  borderRadius: 10,
                  backgroundColor: c.paper,
                  borderWidth: StyleSheet.hairlineWidth,
                  borderColor: c.line,
                }}>
                <Txt muted style={{ fontSize: 11 }}>{t('str.', 'p.')} {page}/{pages}</Txt>
              </View>
            </View>
            {!!w.excerpt && <Txt muted numberOfLines={2} style={styles.small}>{w.excerpt}</Txt>}
          </View>
          <Icon name="chevron-forward" size={16} color={c.dim} />
        </Pressable>
      );
    }

    if (w.kind === 'calendar') {
      const note = notes.find(n => n.id === w.noteId);
      return (
        <Pressable
          key={key}
          onPress={() => {
            if (note) {
              closeSputnik();
              openNote(note, w.line);
            }
          }}
          style={[
            styles.row,
            {
              backgroundColor: c.wash,
              borderRadius: 14,
              borderWidth: StyleSheet.hairlineWidth,
              borderColor: c.line,
              paddingHorizontal: 12,
              paddingVertical: 10,
              gap: 10,
            },
          ]}>
          <View style={{ width: 8, height: 8, borderRadius: 4, backgroundColor: w.bookColor || c.accent }} />
          <View style={styles.grow}>
            <Txt numberOfLines={2} style={{ fontWeight: '500', fontSize: 14 }}>{w.text}</Txt>
            <Txt muted style={styles.small}>{w.date}{w.noteTitle ? ` · ${w.noteTitle}` : ''}</Txt>
          </View>
          <Icon name="chevron-forward" size={16} color={c.dim} />
        </Pressable>
      );
    }

    if (w.kind === 'audio') {
      const { media } = findLiveMedia(w.noteId, w.mediaId);
      if (!media?.files[0]) return null;
      return (
        <View key={key} style={{ gap: 4 }}>
          <Voice
            file={media.files[0]}
            title={media.title}
            peaks={media.peaks}
            transcript={media.transcript}
            noteId={w.noteId}
            media={media}
          />
        </View>
      );
    }

    const { note, media } = findLiveMedia(w.noteId, w.mediaId);
    return (
      <Pressable
        key={key}
        onPress={() => {
          if (w.kind === 'sheet' && media) {
            closeSputnik();
            showStory(media, 0);
          } else if (note) {
            closeSputnik();
            openNote(note);
          }
        }}
        style={[
          styles.row,
          {
            backgroundColor: c.wash,
            borderRadius: 14,
            borderWidth: StyleSheet.hairlineWidth,
            borderColor: c.line,
            paddingHorizontal: 12,
            paddingVertical: 10,
            gap: 10,
          },
        ]}>
        {w.emoji ? (
          <Txt style={{ fontSize: 18 }}>{w.emoji}</Txt>
        ) : (
          <Icon name={w.kind === 'sheet' ? 'create-outline' : 'document-outline'} size={18} color={c.dim} />
        )}
        <View style={styles.grow}>
          <Txt numberOfLines={1} style={{ fontWeight: '600', fontSize: 14 }}>
            {w.title || t('Notatka', 'Note')}
          </Txt>
          {!!(w.bookName || w.excerpt) && (
            <Txt muted numberOfLines={1} style={styles.small}>
              {[w.bookName, w.excerpt].filter(Boolean).join(' · ')}
            </Txt>
          )}
        </View>
        <Icon name="chevron-forward" size={16} color={c.dim} />
      </Pressable>
    );
  };

  // === SPUTNIK 3D VOICE ASSISTANT VIEW ===
  if (voiceOpen) {
    const latestVoiceAssistant = [...messages].reverse().find(m => m.role === 'assistant' && m.voiceTurn);
    const runningTool = latestVoiceAssistant?.tools.slice().reverse().find(tl => tl.running)?.label;

    let phase: SputnikPhase = 'idle';
    let statusLabel = t('Dotknij Sputnika, aby mówić', 'Tap Sputnik to speak');
    let dlPct: number | undefined;

    if (aiStatus.kind === 'downloading') {
      phase = 'downloading';
      statusLabel = aiStatus.detail;
      dlPct = aiStatus.progress;
    } else if (piperStatus.kind === 'downloading') {
      phase = 'downloading';
      statusLabel = piperStatus.detail;
      dlPct = piperStatus.progress;
    } else if (whisperStatus.kind === 'downloading') {
      phase = 'downloading';
      statusLabel = whisperStatus.detail;
      dlPct = whisperStatus.progress;
    } else if (voiceListening) {
      phase = 'listening';
      statusLabel = t('Słucham…', 'Listening…');
    } else if (voiceTranscribing) {
      phase = 'thinking';
      statusLabel = t('Rozpoznaję mowę…', 'Transcribing…');
    } else if (runningTool) {
      phase = 'thinking';
      statusLabel = runningTool;
    } else if (generating) {
      phase = 'thinking';
      statusLabel = aiStatus.kind === 'loading' ? aiStatus.detail : t('Myśli…', 'Thinking…');
    } else if (piperStatus.kind === 'synthesizing') {
      phase = 'thinking';
      statusLabel = t('Przygotowuję głos…', 'Preparing voice…');
    } else if (piperStatus.kind === 'speaking') {
      phase = 'speaking';
      statusLabel = t('Mówi…', 'Speaking…');
    }

    return (
      <View style={[styles.grow, { backgroundColor: c.paper, justifyContent: 'space-between' }]}>
        {/* Top studio bar */}
        <View style={[styles.row, { paddingHorizontal: 16, paddingVertical: 10 }]}>
          <View style={[styles.row, { gap: 8 }]}>
            <SputnikIcon size={18} color={c.ink} />
            <Txt style={{ fontWeight: '600', fontSize: 15 }}>Sputnik</Txt>
            <View style={{ paddingHorizontal: 8, paddingVertical: 2, borderRadius: 10, backgroundColor: c.wash }}>
              <Txt muted style={{ fontSize: 11 }}>Piper · Gemma 3 1B</Txt>
            </View>
          </View>
          <View style={styles.grow} />
          <Action
            icon={voiceMuted ? 'volume-mute-outline' : 'volume-high-outline'}
            color={voiceMuted ? c.dim : c.ink}
            label={voiceMuted ? t('Włącz dźwięk', 'Unmute voice') : t('Wycisz głos', 'Mute voice')}
            onPress={() => {
              setVoiceMuted(m => {
                if (!m) stopPiperPlayback();
                return !m;
              });
            }}
          />
          <Action icon="close" color={c.dim} label={t('Zamknij', 'Close')} onPress={closeSputnik} />
        </View>

        {/* Center 3D Ceramic Sputnik hero + live transcript */}
        <ScrollView
          contentContainerStyle={{ flexGrow: 1, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 22, gap: 12 }}>
          <Sputnik3D
            phase={phase}
            level={voiceLevel}
            dark={dark}
            downloadProgress={dlPct}
            reducedMotion={reduced}
            size={260}
            onPress={handleSputnikTap}
          />
          <Txt muted style={{ fontSize: 13.5, fontWeight: '500', textAlign: 'center' }}>{statusLabel}</Txt>
          {!!voiceLastUser && (
            <Txt muted style={{ fontSize: 14, textAlign: 'center' }}>„{voiceLastUser}”</Txt>
          )}
          {!!voiceError && (
            <View style={{ backgroundColor: c.tint, borderRadius: 12, paddingHorizontal: 12, paddingVertical: 8 }}>
              <Txt style={{ color: c.accent, fontSize: 13, textAlign: 'center' }}>{voiceError}</Txt>
            </View>
          )}
          {!!latestVoiceAssistant?.text.trim() && (
            <Txt style={{ fontSize: 17, lineHeight: 26, fontWeight: '500', textAlign: 'center' }}>
              {latestVoiceAssistant.text.trim()}
            </Txt>
          )}
          {!!latestVoiceAssistant?.widgets.length && (
            <View style={{ width: '100%', gap: 8, marginTop: 6 }}>
              {latestVoiceAssistant.widgets.slice(0, 3).map((w, idx) => renderWidget(w, `voice-w-${idx}`))}
            </View>
          )}
        </ScrollView>

        {/* Minimal bottom controls */}
        <View style={[styles.row, styles.center, { paddingVertical: 14, paddingHorizontal: 20, gap: 12 }]}>
          <Pressable
            onPress={handleSputnikTap}
            style={({ pressed }) => ({
              backgroundColor: c.ink,
              paddingHorizontal: 24,
              height: 44,
              borderRadius: 22,
              alignItems: 'center',
              justifyContent: 'center',
              opacity: pressed ? 0.8 : 1,
            })}>
            <Txt style={{ color: c.paper, fontWeight: '600', fontSize: 15 }}>
              {voiceListening
                ? t('Wyślij', 'Send')
                : generating || voiceTranscribing || piperStatus.kind === 'speaking'
                  ? t('Przerwij i mów', 'Interrupt')
                  : t('Mów', 'Speak')}
            </Txt>
          </Pressable>
          <Pressable
            onPress={closeSputnik}
            style={({ pressed }) => ({
              backgroundColor: c.wash,
              paddingHorizontal: 18,
              height: 44,
              borderRadius: 22,
              alignItems: 'center',
              justifyContent: 'center',
              opacity: pressed ? 0.7 : 1,
            })}>
            <Txt muted style={{ fontWeight: '500', fontSize: 14 }}>{t('Czat', 'Text chat')}</Txt>
          </Pressable>
        </View>
      </View>
    );
  }

  // === STANDARD MINIMALIST AI CHAT VIEW ===
  const hasAlbum = notes.some(n => n.media.some(m => m.kind === 'album'));
  const hasPdf = notes.some(n => n.media.some(m => m.kind === 'pdf'));
  const suggestions = [
    t('Czy mam coś umówione na czwartek?', 'Do I have anything planned for Thursday?'),
    t('Co ostatnio zapisałem w notatkach?', 'What did I write in my recent notes?'),
    hasAlbum
      ? t('Pokaż moje ostatnie zdjęcia', 'Show my recent photos')
      : hasPdf
        ? t('Podsumuj moje dokumenty PDF', 'Summarize my PDF documents')
        : t('Jakie zadania mam jeszcze do zrobienia?', 'What tasks do I still need to finish?'),
  ];

  const downloadPct = aiStatus.kind === 'downloading' ? aiStatus.progress : undefined;

  return (
    <KeyboardAvoidingView
      style={styles.grow}
      behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      keyboardVerticalOffset={Platform.OS === 'ios' ? 92 : 0}>
      {/* Sub-header: scope pills + subtle status whisper + clear */}
      <View style={[styles.row, { paddingHorizontal: 18, paddingBottom: 8, gap: 6 }]}>
        <Pressable
          onPress={() => setScopeBook(false)}
          style={{
            paddingHorizontal: 11,
            paddingVertical: 6,
            borderRadius: 12,
            backgroundColor: !scopeBook ? c.tint : c.wash,
          }}>
          <Txt style={{ fontSize: 12.5, fontWeight: !scopeBook ? '600' : '400', color: !scopeBook ? c.accent : c.dim }}>
            {t('Wszystkie', 'All notes')}
          </Txt>
        </Pressable>
        {book && (
          <Pressable
            onPress={() => setScopeBook(true)}
            style={{
              paddingHorizontal: 11,
              paddingVertical: 6,
              borderRadius: 12,
              backgroundColor: scopeBook ? c.tint : c.wash,
              maxWidth: 150,
            }}>
            <Txt
              numberOfLines={1}
              style={{ fontSize: 12.5, fontWeight: scopeBook ? '600' : '400', color: scopeBook ? c.accent : c.dim }}>
              {book.name}
            </Txt>
          </Pressable>
        )}
        <View style={styles.grow} />
        {(aiStatus.kind === 'downloading' || aiStatus.kind === 'loading') && (
          <View style={[styles.row, { gap: 6, maxWidth: 160 }]}>
            <ThinkingDots color={c.dim} />
            <Txt muted numberOfLines={1} style={{ fontSize: 11.5 }}>{aiStatus.detail}</Txt>
          </View>
        )}
        {messages.length > 0 && !generating && (
          <Action
            icon="refresh-outline"
            size={18}
            color={c.dim}
            label={t('Nowa rozmowa', 'New chat')}
            onPress={() => {
              setMessages([]);
              setVoiceLastUser('');
              setVoiceError('');
            }}
          />
        )}
      </View>

      {/* Empty state or conversation stream */}
      {messages.length === 0 ? (
        <ScrollView
          contentContainerStyle={{ flexGrow: 1, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 24, gap: 16 }}>
          <View
            style={[
              styles.center,
              {
                width: 52,
                height: 52,
                borderRadius: 26,
                backgroundColor: c.wash,
                borderWidth: StyleSheet.hairlineWidth,
                borderColor: c.line,
              },
            ]}>
            <Icon name="sparkles-outline" size={23} color={c.ink} />
          </View>
          <View style={{ alignItems: 'center', gap: 4 }}>
            <Txt style={{ fontSize: 21, fontWeight: '600', letterSpacing: -0.3 }}>
              {t('Asystent Notatnika', 'Notatnik Assistant')}
            </Txt>
            <Txt muted style={{ fontSize: 13.5, textAlign: 'center', maxWidth: 300 }}>
              {t(
                'Przeszukuje notatki, kalendarz, pliki PDF i głosówki — w pełni lokalnie.',
                'Searches notes, calendar, PDFs and voice notes — completely on device.',
              )}
            </Txt>
          </View>
          <View style={{ width: '100%', gap: 8, marginTop: 4 }}>
            {suggestions.map((s, idx) => (
              <Pressable
                key={idx}
                onPress={() => void sendPrompt(s, false)}
                style={({ pressed }) => ({
                  backgroundColor: c.wash,
                  borderWidth: StyleSheet.hairlineWidth,
                  borderColor: c.line,
                  borderRadius: 16,
                  paddingHorizontal: 14,
                  paddingVertical: 11,
                  opacity: pressed ? 0.65 : 1,
                })}>
                <Txt style={{ fontSize: 14 }}>{s}</Txt>
              </Pressable>
            ))}
          </View>
          <Pressable
            onPress={openSputnik}
            style={({ pressed }) => [
              styles.row,
              {
                marginTop: 4,
                gap: 8,
                paddingHorizontal: 16,
                height: 40,
                borderRadius: 20,
                borderWidth: StyleSheet.hairlineWidth,
                borderColor: c.line,
                backgroundColor: c.paper,
                opacity: pressed ? 0.7 : 1,
              },
            ]}>
            <SputnikIcon size={17} color={c.ink} />
            <Txt style={{ fontSize: 14, fontWeight: '500' }}>
              {t('Porozmawiaj ze Sputnikiem', 'Talk to Sputnik')}
            </Txt>
          </Pressable>
        </ScrollView>
      ) : (
        <FlatList
          ref={listRef}
          data={messages}
          keyExtractor={item => String(item.id)}
          contentContainerStyle={{ paddingHorizontal: 18, paddingTop: 6, paddingBottom: 20, gap: 18 }}
          onContentSizeChange={() => listRef.current?.scrollToEnd({ animated: true })}
          renderItem={({ item }) => {
            if (item.role === 'user') {
              return (
                <View style={{ alignItems: 'flex-end' }}>
                  <View
                    style={{
                      maxWidth: '82%',
                      backgroundColor: c.wash,
                      borderRadius: 18,
                      paddingHorizontal: 14,
                      paddingVertical: 10,
                    }}>
                    <Txt style={{ fontSize: 15.5, lineHeight: 22 }}>{item.text}</Txt>
                  </View>
                </View>
              );
            }
            const thinkingActive = item.streaming && !item.text && item.tools.every(tl => !tl.running);
            const allToolsDone = item.tools.length > 0 && item.tools.every(tl => !tl.running);
            return (
              <View style={{ gap: 8 }}>
                {/* Thinking disclosure */}
                {thinkingActive ? (
                  <View style={[styles.row, { gap: 8 }]}>
                    <ThinkingDots color={c.dim} />
                    <Txt muted style={styles.small}>{t('Myśli…', 'Thinking…')}</Txt>
                  </View>
                ) : !!item.thinking.trim() ? (
                  <View style={{ gap: 4 }}>
                    <Pressable
                      onPress={() =>
                        setMessages(prev =>
                          prev.map(m => (m.id === item.id ? { ...m, thinkingExpanded: !m.thinkingExpanded } : m)),
                        )
                      }
                      style={[styles.row, { gap: 4 }]}>
                      <Txt muted style={styles.small}>
                        {en
                          ? `Thought for ${((item.thinkingMs ?? 800) / 1000).toFixed(1)} s`
                          : `Myślał ${((item.thinkingMs ?? 800) / 1000).toFixed(1)} s`}
                      </Txt>
                      <Icon name={item.thinkingExpanded ? 'chevron-down' : 'chevron-forward'} size={13} color={c.dim} />
                    </Pressable>
                    {item.thinkingExpanded && (
                      <View style={{ borderLeftWidth: 2, borderLeftColor: c.line, paddingLeft: 10 }}>
                        <Txt muted style={{ fontSize: 13, lineHeight: 19 }}>{item.thinking.trim()}</Txt>
                      </View>
                    )}
                  </View>
                ) : null}

                {/* Tool activity pills */}
                {item.tools.length > 0 &&
                  (allToolsDone && item.tools.length > 1 && !item.toolsExpanded ? (
                    <Pressable
                      onPress={() =>
                        setMessages(prev =>
                          prev.map(m => (m.id === item.id ? { ...m, toolsExpanded: true } : m)),
                        )
                      }
                      style={[
                        styles.row,
                        {
                          alignSelf: 'flex-start',
                          gap: 6,
                          paddingHorizontal: 10,
                          paddingVertical: 5,
                          borderRadius: 14,
                          backgroundColor: c.wash,
                          borderWidth: StyleSheet.hairlineWidth,
                          borderColor: c.line,
                        },
                      ]}>
                      <Icon name="checkmark" size={13} color={c.dim} />
                      <Txt muted style={{ fontSize: 12.5 }}>
                        {en ? `Checked ${item.tools.length} sources` : `Sprawdzono ${item.tools.length} źródła`}
                      </Txt>
                      <Icon name="chevron-forward" size={13} color={c.dim} />
                    </Pressable>
                  ) : (
                    <View style={{ gap: 5, alignItems: 'flex-start' }}>
                      {item.tools.map(tl => (
                        <View
                          key={tl.id}
                          style={[
                            styles.row,
                            {
                              gap: 6,
                              paddingHorizontal: 10,
                              paddingVertical: 5,
                              borderRadius: 14,
                              backgroundColor: c.wash,
                              borderWidth: StyleSheet.hairlineWidth,
                              borderColor: c.line,
                            },
                          ]}>
                          {tl.running ? (
                            <ThinkingDots color={c.ink} />
                          ) : (
                            <Icon name={tl.ok ? 'checkmark' : 'close'} size={13} color={tl.ok ? c.dim : c.accent} />
                          )}
                          <Txt style={{ fontSize: 12.5, color: tl.running ? c.ink : c.dim }}>
                            {tl.running ? tl.label : tl.summary || tl.label}
                          </Txt>
                        </View>
                      ))}
                    </View>
                  ))}

                {/* Markdown answer */}
                {!!item.text.trim() && <MarkdownText text={item.text} />}

                {/* Error */}
                {!!item.error && (
                  <View style={{ backgroundColor: c.tint, borderRadius: 12, padding: 10 }}>
                    <Txt style={{ color: c.accent, fontSize: 13.5 }}>{item.error}</Txt>
                  </View>
                )}

                {/* Interactive Widgets */}
                {item.widgets.length > 0 && (
                  <View style={{ gap: 8, marginTop: 4 }}>
                    {item.widgets.map((w, idx) => renderWidget(w, `${item.id}-w-${idx}`))}
                  </View>
                )}
              </View>
            );
          }}
        />
      )}

      {/* Floating minimalist composer with Sputnik 3D Voice button */}
      <View style={{ paddingHorizontal: 14, paddingBottom: 10, paddingTop: 4 }}>
        <View
          style={{
            backgroundColor: c.wash,
            borderRadius: 22,
            borderWidth: StyleSheet.hairlineWidth,
            borderColor: c.line,
            overflow: 'hidden',
          }}>
          {downloadPct !== undefined && (
            <View style={{ height: 2, backgroundColor: c.line, width: '100%' }}>
              <View style={{ height: 2, backgroundColor: c.ink, width: `${Math.max(3, downloadPct)}%` }} />
            </View>
          )}
          <View style={[styles.row, { paddingLeft: 14, paddingRight: 6, paddingVertical: 6, gap: 6 }]}>
            <TextInput
              value={input}
              onChangeText={setInput}
              placeholder={t('Zapytaj o swoje notatki…', 'Ask about your notes…')}
              placeholderTextColor={c.dim}
              multiline
              maxLength={2000}
              style={[styles.grow, { color: c.ink, fontSize: 15.5, maxHeight: 110, paddingVertical: 6 }]}
              onSubmitEditing={() => void sendPrompt(input, false)}
            />
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Sputnik"
              onPress={openSputnik}
              style={({ pressed }) => [
                styles.center,
                {
                  width: 36,
                  height: 36,
                  borderRadius: 18,
                  backgroundColor: c.paper,
                  borderWidth: StyleSheet.hairlineWidth,
                  borderColor: c.line,
                  opacity: pressed ? 0.7 : 1,
                },
              ]}>
              <SputnikIcon size={18} color={c.ink} />
            </Pressable>
            {generating ? (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('Zatrzymaj', 'Stop')}
                onPress={() => {
                  stopAiGeneration();
                  setGenerating(false);
                }}
                style={[styles.center, { width: 36, height: 36, borderRadius: 18, backgroundColor: c.ink }]}>
                <Icon name="stop" size={15} color={c.paper} />
              </Pressable>
            ) : (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('Wyślij', 'Send')}
                disabled={!input.trim()}
                onPress={() => void sendPrompt(input, false)}
                style={({ pressed }) => [
                  styles.center,
                  {
                    width: 36,
                    height: 36,
                    borderRadius: 18,
                    backgroundColor: input.trim() ? c.ink : c.line,
                    opacity: pressed ? 0.75 : 1,
                  },
                ]}>
                <Icon name="arrow-up" size={18} color={input.trim() ? c.paper : c.dim} />
              </Pressable>
            )}
          </View>
        </View>
      </View>
    </KeyboardAvoidingView>
  );
}
