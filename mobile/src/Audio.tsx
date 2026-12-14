import {
  RecordingPresets, requestRecordingPermissionsAsync, setAudioModeAsync,
  useAudioPlayer, useAudioPlayerStatus, useAudioRecorder, useAudioRecorderState,
} from 'expo-audio';
import * as DocumentPicker from 'expo-document-picker';
import { randomUUID } from 'expo-crypto';
import { createContext, useContext, useEffect, useId, useRef, useState } from 'react';
import { AppState, Linking, Pressable, View } from 'react-native';
import { readAudio, removeCached, stageAudio } from './files';
import type { Attachment, Media } from './model';
import { Action, Button, Field, Icon, Sheet, Txt, styles, useUI } from './ui';
import { onWhisperStatus, onWhisperTranscript, requestNoteTranscription, type WhisperStatus } from './whisperRuntime';

export const Playback = createContext<{ active?: string; select: (id?: string) => void }>({ select: () => {} });

function clock(seconds: number) {
  return `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;
}

function Wave({ progress = 0, peaks = [] }: { progress?: number; peaks?: number[] }) {
  const { c } = useUI();
  return <View pointerEvents="none" style={[styles.row, { flex: 1, gap: 2, height: 40 }]}>
    {Array.from({ length: 34 }, (_, i) => <View key={i} style={{
      flex: 1, height: 4 + (peaks[Math.floor(i * peaks.length / 34)] ?? 0) / 255 * 28, borderRadius: 3,
      backgroundColor: i / 34 < progress ? c.accent : c.dim, opacity: i / 34 < progress ? 1 : 0.45,
    }} />)}
  </View>;
}

function Player({ file, peaks }: { file: Attachment; peaks?: number[] }) {
  const { t, c } = useUI();
  const player = useAudioPlayer(null, { updateInterval: 200 });
  const status = useAudioPlayerStatus(player);
  const { select } = useContext(Playback);
  const [error, setError] = useState(false);
  const [speed, setSpeed] = useState(1);
  const width = useRef(1);
  useEffect(() => {
    let uri: string | undefined;
    try {
      uri = stageAudio(file).uri;
      player.replace({ uri });
      player.play();
    } catch {
      setError(true);
    }
    const timeout = setTimeout(() => { if (!player.isLoaded) setError(true); }, 10000);
    return () => { clearTimeout(timeout); removeCached(uri); };
  }, [file.data, file.mime, player]);
  const seek = (seconds: number) => player.seekTo(Math.max(0, Math.min(status.duration, seconds))).catch(() => setError(true));
  if (error) return <Button label={t('Błąd odtwarzania · zamknij', 'Playback error · close')} onPress={() => select()} />;
  return <View style={[styles.row, { gap: 4 }]}>
    <Action icon={status.playing ? 'pause' : 'play'} color={c.accent}
      label={status.playing ? t('Wstrzymaj', 'Pause') : t('Odtwórz', 'Play')}
      onPress={async () => {
        if (status.playing) player.pause();
        else {
          if (status.currentTime >= status.duration - 0.1) await seek(0);
          player.play();
        }
      }} />
    <Pressable style={styles.grow} accessibilityRole="adjustable" accessibilityLabel={t('Pozycja', 'Position')}
      accessibilityActions={[{ name: 'increment' }, { name: 'decrement' }]}
      onAccessibilityAction={e => seek(status.currentTime + (e.nativeEvent.actionName === 'increment' ? 5 : -5))}
      onLayout={e => { width.current = e.nativeEvent.layout.width; }}
      onPress={e => seek(status.duration * e.nativeEvent.locationX / width.current)}>
      <Wave peaks={peaks} progress={status.currentTime / (status.duration || 1)} />
    </Pressable>
    <Txt muted style={{ fontSize: 12, fontVariant: ['tabular-nums'] }}>{clock(status.currentTime)} / {clock(status.duration)}</Txt>
    <Button label={`${speed}×`} onPress={() => {
      const next = speed === 2 ? 1 : speed + 0.5;
      player.setPlaybackRate(next);
      setSpeed(next);
    }} />
  </View>;
}

export function Voice({
  file,
  title,
  peaks,
  transcript,
  noteId,
  media,
  wake,
}: {
  file: Attachment;
  title: string;
  peaks?: number[];
  transcript?: string;
  noteId?: string;
  media?: Media;
  wake?: () => void;
}) {
  const { c, t, language } = useUI();
  const id = useId();
  const { active, select } = useContext(Playback);
  const [open, setOpen] = useState(false);
  const [localTranscript, setLocalTranscript] = useState(transcript ?? '');
  const [whisper, setWhisper] = useState<WhisperStatus>({ kind: 'idle' });

  useEffect(() => {
    if (transcript) setLocalTranscript(transcript);
  }, [transcript]);

  useEffect(() => {
    if (!open || !noteId || !media) return;
    const unsubStatus = onWhisperStatus(setWhisper);
    const unsubText = onWhisperTranscript((nid, mid, text) => {
      if (nid === noteId && mid === media.id) setLocalTranscript(text);
    });
    return () => {
      unsubStatus();
      unsubText();
    };
  }, [open, noteId, media]);

  const effectiveText = (localTranscript || transcript || '').trim();

  return <View style={{ backgroundColor: c.wash, borderRadius: 16, paddingHorizontal: 8, paddingVertical: 6 }}>
    <View style={[styles.row, { paddingLeft: 10, paddingRight: 4, paddingTop: 2 }]}>
      <Txt numberOfLines={1} style={[styles.grow, { fontSize: 14, fontWeight: '500' }]}>{title || t('Głosówka', 'Voice note')}</Txt>
      {(!!media || !!effectiveText) && (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t('Transkrypcja', 'Transcript')}
          onPress={() => {
            const next = !open;
            setOpen(next);
            if (next && !effectiveText && noteId && media) {
              requestNoteTranscription(noteId, media, language, true);
            }
          }}
          style={[
            styles.row,
            {
              gap: 4,
              paddingHorizontal: 8,
              paddingVertical: 4,
              borderRadius: 10,
              backgroundColor: open ? c.tint : c.paper,
            },
          ]}>
          <Icon name="chatbox-ellipses-outline" size={14} color={open ? c.accent : effectiveText ? c.ink : c.dim} />
          <Txt style={{ fontSize: 11.5, color: open ? c.accent : c.dim, fontWeight: '500' }}>
            {t('Tekst', 'Text')}
          </Txt>
        </Pressable>
      )}
    </View>
    {active === id ? <Player file={file} peaks={peaks} /> :
      <Pressable accessibilityRole="button" accessibilityLabel={t('Odtwórz', 'Play')} onPress={() => { wake?.(); select(id); }}
        style={[styles.row, { paddingHorizontal: 10, minHeight: 44 }]}>
        <Icon name="play" color={c.accent} />
        <Wave peaks={peaks} />
        <Icon name="volume-medium-outline" size={18} color={c.dim} />
      </Pressable>}
    {open && (
      <View style={{ marginHorizontal: 10, marginTop: 4, marginBottom: 4, paddingTop: 8, borderTopWidth: 0.5, borderTopColor: c.line }}>
        {effectiveText ? (
          <Txt selectable style={{ fontSize: 13.5, lineHeight: 20 }}>{effectiveText}</Txt>
        ) : !noteId ? (
          <Txt muted style={{ fontSize: 12.5 }}>{t('Zapisz notatkę, aby wykonać transkrypcję.', 'Save note to transcribe this recording.')}</Txt>
        ) : whisper.kind === 'error' ? (
          <Txt style={{ fontSize: 12.5, color: c.accent }}>{whisper.message}</Txt>
        ) : (
          <Txt muted style={{ fontSize: 12.5 }}>
            {whisper.kind === 'downloading'
              ? whisper.detail
              : t('Transkrybowanie głosówki (Whisper)…', 'Transcribing voice note (Whisper)…')}
          </Txt>
        )}
      </View>
    )}
  </View>;
}

export function Recorder({ limit, close, add }: { limit: number; close: () => void; add: (media: Media) => void }) {
  const { t, c } = useUI();
  const recorder = useAudioRecorder({ ...RecordingPresets.HIGH_QUALITY, numberOfChannels: 1, sampleRate: 32000, bitRate: 48000, isMeteringEnabled: true });
  const state = useAudioRecorderState(recorder, 250);
  const [title, setTitle] = useState('');
  const [file, setFile] = useState<Attachment>();
  const [phase, setPhase] = useState<'starting' | 'recording' | 'paused' | 'busy' | 'idle'>('starting');
  const [error, setError] = useState('');
  const [denied, setDenied] = useState(false);
  const [peaks, setPeaks] = useState<number[]>([]);
  const levels = useRef<number[]>([]);
  const attempt = useRef(0);
  const live = useRef(true);
  const prepared = useRef(false);
  const pending = useRef(false);
  const message = t('Nie można dodać pliku. Sprawdź format i limit 24 MiB na notatnik.', 'Cannot add this file. Check format and the 24 MiB notebook limit.');

  useEffect(() => {
    if (phase === 'recording' && state.isRecording && state.metering !== undefined) {
      levels.current.push(Math.round(255 * Math.min(1, 10 ** (state.metering / 20))));
    }
  }, [phase, state.durationMillis, state.isRecording, state.metering]);

  async function release() {
    let uri: string | null = null;
    try { uri = recorder.uri; } catch { /* The native view already released it. */ }
    if (prepared.current) {
      prepared.current = false;
      try { await recorder.stop(); } catch { /* Already stopped by the OS. */ }
    }
    await setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(() => {});
    return uri;
  }
  async function start() {
    const id = ++attempt.current;
    const cancelled = () => !live.current || attempt.current !== id;
    setPhase('starting');
    setFile(undefined);
    setError('');
    setDenied(false);
    setPeaks([]);
    levels.current = [];
    try {
      const permission = await requestRecordingPermissionsAsync();
      if (cancelled()) return;
      if (AppState.currentState === 'background') { setPhase('idle'); return; }
      if (!permission.granted) {
        setDenied(!permission.canAskAgain);
        throw new Error('permission');
      }
      await setAudioModeAsync({ allowsRecording: true, playsInSilentMode: true });
      if (cancelled()) { await release(); return; }
      await recorder.prepareToRecordAsync();
      prepared.current = true;
      if (cancelled() || AppState.currentState !== 'active') {
        removeCached(await release());
        if (live.current) setPhase('idle');
        return;
      }
      recorder.record();
      setPhase('recording');
    } catch {
      if (!live.current) return;
      removeCached(await release());
      setPhase('idle');
      setError(t('Nie można nagrywać. Sprawdź uprawnienia mikrofonu lub dodaj plik.', 'Cannot record. Check microphone permissions or add a file.'));
    }
  }
  async function finish(cancel: boolean) {
    if (pending.current) return;
    pending.current = true;
    ++attempt.current;
    setPhase('busy');
    try {
      const uri = await release();
      if (cancel) {
        removeCached(uri);
        close();
      } else if (uri) {
        setFile(await readAudio(uri, limit));
        const samples = levels.current;
        const count = Math.min(40, samples.length);
        setPeaks(Array.from({ length: count }, (_, i) => {
          let peak = 0;
          for (let j = Math.floor(i * samples.length / count); j < Math.floor((i + 1) * samples.length / count); j++) peak = Math.max(peak, samples[j]);
          return peak;
        }));
      }
      else setError(message);
    } catch {
      setError(message);
    } finally {
      setPhase('idle');
      pending.current = false;
    }
  }
  useEffect(() => {
    live.current = true;
    void start();
    const sub = AppState.addEventListener('change', status => {
      if (status === 'background' && prepared.current) void finish(true);
    });
    return () => {
      live.current = false;
      sub.remove();
      ++attempt.current;
      void release().then(removeCached);
    };
  }, []);
  async function pick() {
    setPhase('busy');
    setError('');
    try {
      const result = await DocumentPicker.getDocumentAsync({ type: 'audio/*', copyToCacheDirectory: true });
      if (result.canceled) return;
      const item = result.assets[0];
      setFile(await readAudio(item.uri, limit, item.mimeType));
      setPeaks([]);
      setTitle(item.name);
    } catch {
      setError(message);
    } finally {
      setPhase('idle');
    }
  }
  const recording = phase === 'recording';
  return <Sheet title={t('Głosówka', 'Voice note')} close={() => void finish(true)}>
    {file ? <>
      <Field placeholder={t('Nazwa nagrania', 'Recording name')} value={title} onChangeText={setTitle} />
      <Voice file={file} title={title} peaks={peaks} />
      <Button solid icon="add" label={t('Wstaw nagranie', 'Insert recording')} onPress={() => add({
        kind: 'audio', id: randomUUID(), title: title.trim() || t('Głosówka', 'Voice note'), files: [file], peaks,
      })} />
    </> : <View style={[styles.center, { paddingVertical: 22, gap: 14 }]}>
      <Icon name="mic" size={33} color={recording ? c.accent : c.dim} />
      <Txt style={[styles.title, { fontVariant: ['tabular-nums'] }]}>{clock(state.durationMillis / 1000)}</Txt>
      {(recording || phase === 'paused') && <View style={styles.row}>
        <Button label={recording ? t('Pauza', 'Pause') : t('Wznów', 'Resume')} icon={recording ? 'pause' : 'mic'} onPress={() => {
          if (recording) recorder.pause();
          else recorder.record();
          setPhase(recording ? 'paused' : 'recording');
        }} />
        <Button label={t('Zatrzymaj', 'Stop')} solid icon="stop" onPress={() => void finish(false)} />
      </View>}
    </View>}
    {!!error && <Txt style={{ color: c.accent }}>{error}</Txt>}
    {denied && <Button label={t('Otwórz ustawienia mikrofonu', 'Open microphone settings')} onPress={() => void Linking.openSettings().catch(() => {})} />}
    {phase === 'idle' && <View style={[styles.row, styles.center]}>
      <Button icon="mic-outline" label={t('Nagraj ponownie', 'Record again')} onPress={start} />
      <Button icon="attach" label={t('Dodaj plik', 'Add file')} onPress={pick} />
    </View>}
  </Sheet>;
}
