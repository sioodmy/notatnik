import {
  RecordingPresets,
  requestRecordingPermissionsAsync,
  setAudioModeAsync,
  useAudioRecorder,
  useAudioRecorderState,
} from 'expo-audio';
import * as DocumentPicker from 'expo-document-picker';
import { randomUUID } from 'expo-crypto';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Animated,
  AppState,
  Linking,
  PanResponder,
  Pressable,
  StyleSheet,
  Vibration,
  View,
} from 'react-native';
import { readAudio, removeCached } from './files';
import type { Media } from './model';
import { formatDuration } from './transcript';
import { Icon, Txt, styles, useUI } from './ui';
import { onWhisperStatus, transcribeDictation, type WhisperStatus } from './whisperRuntime';

export type CaptureMode = 'voice' | 'dictate';
type Phase = 'idle' | 'picker' | 'holding' | 'locked' | 'finishing' | 'transcribing';

const HOLD_DELAY_MS = 145;
const LOCK_DRAG_Y = 72;
const MODE_DRAG_X = 26;
const BAR_COUNT = 12;

function hapticTick(pattern: number | number[] = 12) {
  try {
    Vibration.vibrate(pattern);
  } catch {
    // Ignore on platforms without vibrator permission
  }
}

export type VoiceCaptureProps = {
  disabled?: boolean;
  limit: number;
  onVoiceReady: (media: Media) => void;
  onDictationReady: (text: string) => void;
  onActiveChange?: (active: boolean) => void;
};

/**
 * Apple-grade morphing microphone control for the mobile editor toolbar.
 * - Quick tap: morphs open a 2-option floating capsule (Voice Note vs Dictation + Attach audio file).
 * - Press & hold: immediately starts recording with sound-reactive waveform & floating orb.
 *   - Slide LEFT: switches to Dictation (speech -> text + auto date tags).
 *   - Slide RIGHT: switches to Voice Note (compressed audio + transcript).
 *   - Slide UP into the floating Padlock: locks recording hands-free (ideal for lectures).
 *   - Release without lock: finishes immediately.
 */
export function useVoiceCapture({
  disabled,
  limit,
  onVoiceReady,
  onDictationReady,
  onActiveChange,
}: VoiceCaptureProps) {
  const { c, t, language, theme, reduced } = useUI();
  const dark = theme === 'dark';
  const dictateAccent = dark ? '#88a4ff' : '#4a66e0';
  const dictateTint = dark ? '#222a47' : '#edf1ff';

  // Mono 22.05 kHz AAC @ 24 kbps (~180 KB/min = 10.8 MB/hr). Recordings >= 5 min get
  // further crushed to 16 kHz @ 12-16 kbps (~5.4-7.2 MB/hr) on finish.
  const recorder = useAudioRecorder({
    ...RecordingPresets.HIGH_QUALITY,
    numberOfChannels: 1,
    sampleRate: 22050,
    bitRate: 24000,
    isMeteringEnabled: true,
  });
  const recState = useAudioRecorderState(recorder, 70);

  const [phase, setPhase] = useState<Phase>('idle');
  const [mode, setMode] = useState<CaptureMode>('voice');
  const [paused, setPaused] = useState(false);
  const [bars, setBars] = useState<number[]>(() => new Array(BAR_COUNT).fill(0.12));
  const [whisper, setWhisper] = useState<WhisperStatus>({ kind: 'idle' });
  const [lockProximity, setLockProximity] = useState(0);

  const phaseRef = useRef<Phase>('idle');
  phaseRef.current = phase;
  const modeRef = useRef<CaptureMode>('voice');
  modeRef.current = mode;
  const pausedRef = useRef(false);
  pausedRef.current = paused;
  const disabledRef = useRef(!!disabled);
  disabledRef.current = !!disabled;

  const preparedRef = useRef(false);
  const startingRef = useRef(false);
  const cancelledStartRef = useRef(false);
  const pendingFinishRef = useRef<{ cancel: boolean; mode: CaptureMode } | null>(null);
  const finishingRef = useRef(false);
  const attemptRef = useRef(0);
  const holdTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const pressStartMsRef = useRef(0);
  const recordStartMsRef = useRef(0);
  const levelsRef = useRef<number[]>([]);
  const liveLevelRef = useRef(0.12);
  const mountedRef = useRef(true);

  const onVoiceRef = useRef(onVoiceReady);
  onVoiceRef.current = onVoiceReady;
  const onDictateRef = useRef(onDictationReady);
  onDictateRef.current = onDictationReady;
  const onActiveRef = useRef(onActiveChange);
  onActiveRef.current = onActiveChange;

  // Native-driver animated values for buttery 60-120fps morphing
  const micScale = useRef(new Animated.Value(1)).current;
  const pickerAnim = useRef(new Animated.Value(0)).current;
  const hudAnim = useRef(new Animated.Value(0)).current;
  const lockRevealAnim = useRef(new Animated.Value(0)).current;
  const lockSnapAnim = useRef(new Animated.Value(1)).current;
  const dragX = useRef(new Animated.Value(0)).current;
  const dragY = useRef(new Animated.Value(0)).current;
  const pulseAnim = useRef(new Animated.Value(0)).current;
  const haloAnim = useRef(new Animated.Value(1)).current;

  useEffect(() => {
    onActiveRef.current?.(phase !== 'idle');
  }, [phase]);

  useEffect(() => {
    if (phase !== 'transcribing') return;
    return onWhisperStatus(setWhisper);
  }, [phase]);

  // Breathing pulse loop while recording or transcribing
  useEffect(() => {
    if (reduced || (phase !== 'holding' && phase !== 'locked' && phase !== 'transcribing') || paused) {
      pulseAnim.setValue(0);
      return;
    }
    const loop = Animated.loop(
      Animated.sequence([
        Animated.timing(pulseAnim, { toValue: 1, duration: 750, useNativeDriver: true }),
        Animated.timing(pulseAnim, { toValue: 0, duration: 750, useNativeDriver: true }),
      ]),
    );
    loop.start();
    return () => loop.stop();
  }, [phase, paused, reduced, pulseAnim]);

  // Spring-morph the tap picker in/out
  useEffect(() => {
    if (phase === 'picker') {
      Animated.spring(pickerAnim, {
        toValue: 1,
        tension: 300,
        friction: 22,
        useNativeDriver: true,
      }).start();
    } else {
      pickerAnim.setValue(0);
    }
  }, [phase, pickerAnim]);

  // Spring-morph the active HUD in/out
  useEffect(() => {
    if (phase === 'holding' || phase === 'locked' || phase === 'transcribing' || phase === 'finishing') {
      Animated.spring(hudAnim, {
        toValue: 1,
        tension: 280,
        friction: 22,
        useNativeDriver: true,
      }).start();
    } else {
      hudAnim.setValue(0);
    }
  }, [phase, hudAnim]);

  // Spring-morph the floating Padlock Track while holding
  useEffect(() => {
    if (phase === 'holding') {
      Animated.spring(lockRevealAnim, {
        toValue: 1,
        tension: 260,
        friction: 20,
        useNativeDriver: true,
      }).start();
    } else {
      lockRevealAnim.setValue(0);
      setLockProximity(0);
    }
  }, [phase, lockRevealAnim]);

  // Real-time metering -> rolling equalizer bars & sound-reactive halo
  useEffect(() => {
    if ((phase === 'holding' || phase === 'locked') && recState.isRecording && !paused && recState.metering !== undefined) {
      const db = recState.metering;
      const linear = Math.min(1, 10 ** (db / 20));
      levelsRef.current.push(Math.round(255 * linear));
      const norm = Math.pow(Math.max(0, Math.min(1, (db + 52) / 48)), 0.72);
      const smoothed = liveLevelRef.current * 0.35 + norm * 0.65;
      liveLevelRef.current = smoothed;
      setBars(prev => [...prev.slice(1), Math.max(0.1, smoothed)]);
      if (!reduced && phase === 'holding') {
        Animated.spring(haloAnim, {
          toValue: 1 + smoothed * 0.42,
          tension: 240,
          friction: 14,
          useNativeDriver: true,
        }).start();
      }
    }
  }, [phase, paused, recState.durationMillis, recState.isRecording, recState.metering, reduced, haloAnim]);

  const releaseRecorder = useCallback(async (): Promise<string | null> => {
    let uri: string | null = null;
    try {
      uri = recorder.uri;
    } catch {
      // Native view already released
    }
    if (preparedRef.current) {
      preparedRef.current = false;
      try {
        await recorder.stop();
      } catch {
        // Already stopped
      }
    }
    await setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(() => {});
    return uri;
  }, [recorder]);

  const resetToIdle = useCallback(() => {
    dragX.setValue(0);
    dragY.setValue(0);
    haloAnim.setValue(1);
    setPaused(false);
    setBars(new Array(BAR_COUNT).fill(0.12));
    setLockProximity(0);
    setPhase('idle');
  }, [dragX, dragY, haloAnim]);

  const finishRecording = useCallback(
    async (cancel: boolean, chosenMode: CaptureMode) => {
      if (finishingRef.current) return;
      if (startingRef.current) {
        pendingFinishRef.current = { cancel, mode: chosenMode };
        if (cancel) cancelledStartRef.current = true;
        return;
      }
      finishingRef.current = true;
      ++attemptRef.current;
      const elapsedMs = Math.max(recState.durationMillis || 0, Date.now() - recordStartMsRef.current);

      if (cancel) {
        try {
          removeCached(await releaseRecorder());
        } finally {
          finishingRef.current = false;
          if (mountedRef.current) resetToIdle();
        }
        return;
      }

      // Guard against accidental micro-holds (< 320ms)
      if (elapsedMs < 320 && !preparedRef.current) {
        try {
          removeCached(await releaseRecorder());
        } finally {
          finishingRef.current = false;
          if (mountedRef.current) resetToIdle();
        }
        return;
      }

      setPhase(chosenMode === 'dictate' ? 'transcribing' : 'finishing');
      try {
        const uri = await releaseRecorder();
        if (!uri) {
          if (mountedRef.current) resetToIdle();
          return;
        }
        const durationSecs = Math.max(1, Math.round(elapsedMs / 1000));
        if (chosenMode === 'dictate') {
          const clip = await readAudio(uri, Math.min(limit, 24 * 1024 * 1024), 'audio/mp4');
          const text = await transcribeDictation(clip.data, clip.mime, language);
          if (!mountedRef.current) return;
          if (text.trim()) {
            onDictateRef.current(text.trim());
          } else {
            Alert.alert(
              t('Dyktowanie', 'Dictation'),
              t('Nie rozpoznano mowy. Spróbuj ponownie.', 'No speech detected. Try again.'),
            );
          }
          resetToIdle();
        } else {
          const file = await readAudio(uri, limit, 'audio/mp4', durationSecs);
          const samples = levelsRef.current;
          const count = Math.min(44, samples.length);
          const peaks = Array.from({ length: count }, (_, i) => {
            let peak = 0;
            for (
              let j = Math.floor((i * samples.length) / count);
              j < Math.floor(((i + 1) * samples.length) / count);
              j++
            ) {
              peak = Math.max(peak, samples[j]);
            }
            return peak;
          });
          const title = durationSecs >= 900 ? t('Wykład', 'Lecture') : t('Głosówka', 'Voice note');
          if (!mountedRef.current) return;
          onVoiceRef.current({
            id: randomUUID(),
            kind: 'audio',
            title,
            files: [file],
            peaks,
            durationSecs,
            recordedAt: Date.now(),
          });
          resetToIdle();
        }
      } catch (err) {
        if (!mountedRef.current) return;
        resetToIdle();
        const detail = err instanceof Error && err.message ? err.message : '';
        Alert.alert(
          chosenMode === 'dictate' ? t('Dyktowanie', 'Dictation') : t('Głosówka', 'Voice note'),
          chosenMode === 'dictate'
            ? detail || t('Nie udało się rozpoznać mowy.', 'Could not transcribe speech.')
            : t(
                'Nie można zapisać nagrania. Sprawdź limit 24 MiB na notatnik.',
                'Cannot save recording. Check the 24 MiB notebook limit.',
              ),
        );
      } finally {
        finishingRef.current = false;
      }
    },
    [language, limit, recState.durationMillis, releaseRecorder, resetToIdle, t],
  );

  const startRecording = useCallback(
    async (initialMode: CaptureMode, startLocked: boolean) => {
      const id = ++attemptRef.current;
      startingRef.current = true;
      cancelledStartRef.current = false;
      pendingFinishRef.current = null;
      levelsRef.current = [];
      setPaused(false);
      setBars(new Array(BAR_COUNT).fill(0.14));
      setMode(initialMode);
      modeRef.current = initialMode;
      setPhase(startLocked ? 'locked' : 'holding');
      phaseRef.current = startLocked ? 'locked' : 'holding';

      const aborted = () => !mountedRef.current || attemptRef.current !== id || cancelledStartRef.current;
      try {
        const perm = await requestRecordingPermissionsAsync();
        if (aborted()) {
          startingRef.current = false;
          if (mountedRef.current) resetToIdle();
          return;
        }
        if (!perm.granted) {
          startingRef.current = false;
          resetToIdle();
          Alert.alert(
            t('Brak dostępu do mikrofonu', 'Microphone permission needed'),
            t(
              'Zezwól aplikacji Notatnik na dostęp do mikrofonu w ustawieniach.',
              'Allow Notatnik to access the microphone in device settings.',
            ),
            perm.canAskAgain
              ? [{ text: 'OK' }]
              : [
                  { text: t('Anuluj', 'Cancel'), style: 'cancel' },
                  { text: t('Ustawienia', 'Settings'), onPress: () => void Linking.openSettings().catch(() => {}) },
                ],
          );
          return;
        }
        await setAudioModeAsync({ allowsRecording: true, playsInSilentMode: true });
        if (aborted()) {
          startingRef.current = false;
          await releaseRecorder();
          if (mountedRef.current) resetToIdle();
          return;
        }
        await recorder.prepareToRecordAsync();
        preparedRef.current = true;
        if (aborted()) {
          startingRef.current = false;
          removeCached(await releaseRecorder());
          if (mountedRef.current) resetToIdle();
          return;
        }
        recordStartMsRef.current = Date.now();
        recorder.record();
        startingRef.current = false;

        // If user already released their finger while the OS was preparing audio, handle cleanly!
        const queued = pendingFinishRef.current as { cancel: boolean; mode: CaptureMode } | null;
        pendingFinishRef.current = null;
        if (queued) {
          void finishRecording(queued.cancel, queued.mode);
        }
      } catch {
        startingRef.current = false;
        removeCached(await releaseRecorder());
        if (mountedRef.current) {
          resetToIdle();
          Alert.alert(
            t('Błąd nagrywania', 'Recording error'),
            t('Sprawdź dostęp do mikrofonu i spróbuj ponownie.', 'Check microphone access and try again.'),
          );
        }
      }
    },
    [finishRecording, recorder, releaseRecorder, resetToIdle, t],
  );

  const pickAudioFile = useCallback(async () => {
    setPhase('idle');
    try {
      const result = await DocumentPicker.getDocumentAsync({ type: 'audio/*', copyToCacheDirectory: true });
      if (result.canceled || !result.assets.length) return;
      const item = result.assets[0];
      setPhase('finishing');
      const file = await readAudio(item.uri, limit, item.mimeType || 'audio/mp4');
      if (!mountedRef.current) return;
      onVoiceRef.current({
        id: randomUUID(),
        kind: 'audio',
        title: (item.name || t('Głosówka', 'Voice note')).replace(/\.[^.]+$/, '').slice(0, 120),
        files: [file],
        peaks: [],
        recordedAt: Date.now(),
      });
      resetToIdle();
    } catch {
      if (!mountedRef.current) return;
      resetToIdle();
      Alert.alert(
        t('Plik audio', 'Audio file'),
        t(
          'Nie można dodać pliku. Sprawdź format i limit 24 MiB na notatnik.',
          'Cannot add this file. Check format and the 24 MiB notebook limit.',
        ),
      );
    }
  }, [limit, resetToIdle, t]);

  // Protect long locked lectures on background instead of discarding them!
  useEffect(() => {
    mountedRef.current = true;
    const sub = AppState.addEventListener('change', next => {
      if (next === 'background' && preparedRef.current) {
        if (phaseRef.current === 'holding') {
          void finishRecording(true, modeRef.current);
        } else if (phaseRef.current === 'locked' && !pausedRef.current) {
          try {
            recorder.pause();
            setPaused(true);
          } catch {
            // Ignore OS pause refusal
          }
        }
      }
    });
    return () => {
      mountedRef.current = false;
      clearTimeout(holdTimerRef.current);
      sub.remove();
      ++attemptRef.current;
      void releaseRecorder().then(removeCached);
    };
  }, [finishRecording, recorder, releaseRecorder]);

  // Ref wrappers so PanResponder never holds stale callbacks
  const startRecRef = useRef(startRecording);
  startRecRef.current = startRecording;
  const finishRecRef = useRef(finishRecording);
  finishRecRef.current = finishRecording;

  const panResponder = useMemo(
    () =>
      PanResponder.create({
        onStartShouldSetPanResponder: () => !disabledRef.current && (phaseRef.current === 'idle' || phaseRef.current === 'picker'),
        onMoveShouldSetPanResponder: () => !disabledRef.current && (phaseRef.current === 'idle' || phaseRef.current === 'holding'),
        onPanResponderTerminationRequest: () => false,
        onPanResponderGrant: () => {
          if (disabledRef.current) return;
          if (phaseRef.current === 'picker') {
            setPhase('idle');
            return;
          }
          pressStartMsRef.current = Date.now();
          dragX.setValue(0);
          dragY.setValue(0);
          Animated.spring(micScale, { toValue: 0.9, tension: 320, friction: 18, useNativeDriver: true }).start();

          clearTimeout(holdTimerRef.current);
          holdTimerRef.current = setTimeout(() => {
            if (phaseRef.current === 'idle') {
              hapticTick(14);
              Animated.spring(micScale, { toValue: 1.12, tension: 260, friction: 16, useNativeDriver: true }).start();
              void startRecRef.current('voice', false);
            }
          }, HOLD_DELAY_MS);
        },
        onPanResponderMove: (_evt, g) => {
          if (disabledRef.current) return;
          const dist = Math.hypot(g.dx, g.dy);
          // Immediate hold promotion if user drags before HOLD_DELAY_MS
          if (phaseRef.current === 'idle' && dist > 9) {
            clearTimeout(holdTimerRef.current);
            hapticTick(14);
            const initial: CaptureMode = g.dx < -14 ? 'dictate' : 'voice';
            Animated.spring(micScale, { toValue: 1.12, tension: 260, friction: 16, useNativeDriver: true }).start();
            void startRecRef.current(initial, false);
            return;
          }
          if (phaseRef.current !== 'holding') return;

          // Rubber-banded orb tracking
          const clampedX = Math.max(-72, Math.min(54, g.dx * 0.78));
          const clampedY = Math.max(-LOCK_DRAG_Y - 10, Math.min(10, g.dy * 0.85));
          dragX.setValue(clampedX);
          dragY.setValue(clampedY);

          // Horizontal slide LEFT -> Dictate, RIGHT -> Voice Note (latches cleanly!)
          if (g.dx <= -MODE_DRAG_X && modeRef.current !== 'dictate') {
            modeRef.current = 'dictate';
            setMode('dictate');
            hapticTick(10);
          } else if (g.dx >= MODE_DRAG_X && modeRef.current !== 'voice') {
            modeRef.current = 'voice';
            setMode('voice');
            hapticTick(10);
          }

          // Vertical slide UP -> Padlock proximity & snap-to-lock!
          const prox = Math.max(0, Math.min(1, -g.dy / LOCK_DRAG_Y));
          setLockProximity(prox);
          if (g.dy <= -LOCK_DRAG_Y) {
            hapticTick([0, 14, 34, 18]);
            phaseRef.current = 'locked';
            setPhase('locked');
            dragX.setValue(0);
            dragY.setValue(0);
            Animated.sequence([
              Animated.spring(lockSnapAnim, { toValue: 1.24, tension: 340, friction: 14, useNativeDriver: true }),
              Animated.spring(lockSnapAnim, { toValue: 1, tension: 260, friction: 18, useNativeDriver: true }),
            ]).start();
          }
        },
        onPanResponderRelease: () => {
          clearTimeout(holdTimerRef.current);
          Animated.spring(micScale, { toValue: 1, tension: 280, friction: 20, useNativeDriver: true }).start();
          if (phaseRef.current === 'idle') {
            // Quick tap -> open Apple 2-option floating capsule!
            hapticTick(8);
            setPhase('picker');
          } else if (phaseRef.current === 'holding') {
            const heldMs = Date.now() - pressStartMsRef.current;
            if (heldMs < 360) {
              // Too short -> cancel cleanly without noisy empty clip
              void finishRecRef.current(true, modeRef.current);
            } else {
              void finishRecRef.current(false, modeRef.current);
            }
          }
          // If phaseRef.current === 'locked', finger lift does nothing (hands-free mode!)
        },
        onPanResponderTerminate: () => {
          clearTimeout(holdTimerRef.current);
          Animated.spring(micScale, { toValue: 1, tension: 280, friction: 20, useNativeDriver: true }).start();
          if (phaseRef.current === 'holding') {
            void finishRecRef.current(true, modeRef.current);
          }
        },
      }),
    [dragX, dragY, lockSnapAnim, micScale],
  );

  const dismissPicker = useCallback(() => {
    if (phase === 'picker') setPhase('idle');
  }, [phase]);

  const confirmDiscardLocked = useCallback(() => {
    const secs = Math.floor((recState.durationMillis || 0) / 1000);
    if (secs >= 15) {
      Alert.alert(
        t('Odrzucić nagranie?', 'Discard recording?'),
        `${formatDuration(secs)}`,
        [
          { text: t('Zostaw', 'Keep'), style: 'cancel' },
          {
            text: t('Odrzuć', 'Discard'),
            style: 'destructive',
            onPress: () => void finishRecording(true, modeRef.current),
          },
        ],
      );
    } else {
      void finishRecording(true, modeRef.current);
    }
  }, [finishRecording, recState.durationMillis, t]);

  const togglePause = useCallback(() => {
    if (paused) {
      recorder.record();
      setPaused(false);
    } else {
      recorder.pause();
      setPaused(true);
    }
  }, [paused, recorder]);

  const isVoice = mode === 'voice';
  const activeColor = isVoice ? c.accent : dictateAccent;
  const activeSurface = isVoice ? c.tint : dictateTint;
  const secs = Math.floor((recState.durationMillis || 0) / 1000);
  const dotOpacity = pulseAnim.interpolate({ inputRange: [0, 1], outputRange: [1, 0.28] });

  const trigger = (
    <Animated.View
      {...panResponder.panHandlers}
      accessibilityRole="button"
      accessibilityLabel={t('Nagraj głosówkę lub dyktuj (przytrzymaj dla gestów)', 'Record voice note or dictate (hold for gestures)')}
      style={[
        styles.center,
        {
          width: 40,
          height: 38,
          borderRadius: 12,
          backgroundColor: phase === 'picker' ? c.tint : 'transparent',
          transform: [{ scale: micScale }],
        },
      ]}>
      <Icon
        name={phase === 'picker' ? 'mic' : 'mic-outline'}
        size={21}
        color={phase === 'picker' ? c.accent : c.ink}
      />
    </Animated.View>
  );

  const overlay = phase === 'idle' ? null : (
    <>
      {/* Tap-outside backdrop for picker */}
      {phase === 'picker' && (
        <Pressable
          accessibilityLabel={t('Zamknij', 'Close')}
          onPress={dismissPicker}
          style={{
            position: 'absolute',
            top: -1200,
            left: 0,
            right: 0,
            bottom: 54,
            zIndex: 18,
          }}
        />
      )}

      {/* State 1: Quick-Tap Floating 2-Mode Apple Capsule */}
      {phase === 'picker' && (
        <Animated.View
          style={{
            position: 'absolute',
            right: 12,
            bottom: 58,
            zIndex: 25,
            backgroundColor: c.paper,
            borderRadius: 22,
            borderWidth: StyleSheet.hairlineWidth,
            borderColor: c.line,
            padding: 8,
            gap: 8,
            width: 304,
            shadowColor: '#000',
            shadowOffset: { width: 0, height: 10 },
            shadowOpacity: dark ? 0.45 : 0.14,
            shadowRadius: 22,
            elevation: 12,
            opacity: pickerAnim,
            transform: [
              { translateY: pickerAnim.interpolate({ inputRange: [0, 1], outputRange: [14, 0] }) },
              { scale: pickerAnim.interpolate({ inputRange: [0, 1], outputRange: [0.9, 1] }) },
            ],
          }}>
          <View style={[styles.row, { gap: 8 }]}>
            <Pressable
              accessibilityRole="button"
              onPress={() => {
                hapticTick(12);
                void startRecording('voice', true);
              }}
              style={({ pressed }) => ({
                flex: 1,
                borderRadius: 16,
                backgroundColor: c.tint,
                paddingVertical: 11,
                paddingHorizontal: 10,
                gap: 6,
                opacity: pressed ? 0.72 : 1,
              })}>
              <View style={[styles.center, { width: 32, height: 32, borderRadius: 16, backgroundColor: c.accent }]}>
                <Icon name="mic" size={17} color="#fff" />
              </View>
              <View>
                <Txt style={{ fontSize: 14.5, fontWeight: '700', color: c.ink }}>{t('Głosówka', 'Voice note')}</Txt>
                <Txt muted style={{ fontSize: 11.5 }}>{t('Nagranie + tekst', 'Audio + text')}</Txt>
              </View>
            </Pressable>

            <Pressable
              accessibilityRole="button"
              onPress={() => {
                hapticTick(12);
                void startRecording('dictate', true);
              }}
              style={({ pressed }) => ({
                flex: 1,
                borderRadius: 16,
                backgroundColor: dictateTint,
                paddingVertical: 11,
                paddingHorizontal: 10,
                gap: 6,
                opacity: pressed ? 0.72 : 1,
              })}>
              <View style={[styles.center, { width: 32, height: 32, borderRadius: 16, backgroundColor: dictateAccent }]}>
                <Icon name="chatbox-ellipses" size={16} color="#fff" />
              </View>
              <View>
                <Txt style={{ fontSize: 14.5, fontWeight: '700', color: c.ink }}>{t('Dyktowanie', 'Dictate')}</Txt>
                <Txt muted style={{ fontSize: 11.5 }}>{t('Tekst + daty', 'Text + dates')}</Txt>
              </View>
            </Pressable>
          </View>

          <View style={[styles.row, { justifyContent: 'space-between', paddingHorizontal: 4 }]}>
            <Txt muted style={{ fontSize: 11, flex: 1 }}>
              {t('Przytrzymaj 🎙  ·  ← dyktuj  ·  głosówka →  ·  ↑ blokada', 'Hold 🎙  ·  ← dictate  ·  voice →  ·  ↑ lock')}
            </Txt>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={t('Dodaj plik audio', 'Attach audio file')}
              onPress={() => void pickAudioFile()}
              style={({ pressed }) => [
                styles.center,
                {
                  width: 30,
                  height: 30,
                  borderRadius: 15,
                  backgroundColor: c.wash,
                  opacity: pressed ? 0.65 : 1,
                },
              ]}>
              <Icon name="attach" size={16} color={c.ink} />
            </Pressable>
          </View>
        </Animated.View>
      )}

      {/* State 2A: Floating Slide-Up Padlock Track (while holding) */}
      {phase === 'holding' && (
        <Animated.View
          pointerEvents="none"
          style={{
            position: 'absolute',
            right: 48,
            bottom: 66,
            zIndex: 30,
            width: 48,
            height: 92,
            borderRadius: 24,
            backgroundColor: c.paper,
            borderWidth: 1,
            borderColor: lockProximity > 0.45 ? activeColor : c.line,
            alignItems: 'center',
            justifyContent: 'space-between',
            paddingVertical: 8,
            shadowColor: '#000',
            shadowOffset: { width: 0, height: 8 },
            shadowOpacity: dark ? 0.45 : 0.16,
            shadowRadius: 16,
            elevation: 10,
            opacity: lockRevealAnim,
            transform: [
              {
                translateY: Animated.add(
                  lockRevealAnim.interpolate({ inputRange: [0, 1], outputRange: [28, 0] }),
                  dragY.interpolate({ inputRange: [-LOCK_DRAG_Y, 0], outputRange: [-8, 0], extrapolate: 'clamp' }),
                ),
              },
              {
                scale: 1 + lockProximity * 0.14,
              },
            ],
          }}>
          <View
            style={[
              styles.center,
              {
                width: 34,
                height: 34,
                borderRadius: 17,
                backgroundColor: lockProximity > 0.6 ? activeColor : activeSurface,
              },
            ]}>
            <Icon
              name={lockProximity > 0.8 ? 'lock-closed' : 'lock-open-outline'}
              size={18}
              color={lockProximity > 0.6 ? '#fff' : activeColor}
            />
          </View>
          <View style={{ alignItems: 'center', opacity: Math.max(0.15, 1 - lockProximity) }}>
            <Icon name="chevron-up" size={14} color={c.dim} />
            <Icon name="chevron-up" size={12} color={c.dim} />
          </View>
        </Animated.View>
      )}

      {/* State 2B: Active Morphing Hold Capsule + Floating Sound-Reactive Orb */}
      {phase === 'holding' && (
        <Animated.View
          pointerEvents="none"
          style={{
            position: 'absolute',
            left: 8,
            right: 8,
            bottom: 4,
            minHeight: 50,
            zIndex: 28,
            borderRadius: 25,
            backgroundColor: c.paper,
            borderWidth: 1.25,
            borderColor: activeColor + '55',
            paddingLeft: 14,
            paddingRight: 8,
            paddingVertical: 6,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 8,
            shadowColor: activeColor,
            shadowOffset: { width: 0, height: 6 },
            shadowOpacity: dark ? 0.35 : 0.16,
            shadowRadius: 16,
            elevation: 10,
            opacity: hudAnim,
            transform: [
              { scale: hudAnim.interpolate({ inputRange: [0, 1], outputRange: [0.92, 1] }) },
            ],
          }}>
          {/* Live Dot + Timer + Mini Equalizer */}
          <Animated.View
            style={{
              width: 9,
              height: 9,
              borderRadius: 5,
              backgroundColor: activeColor,
              opacity: dotOpacity,
            }}
          />
          <Txt style={{ fontSize: 14, fontWeight: '700', fontVariant: ['tabular-nums'], minWidth: 38 }}>
            {formatDuration(secs)}
          </Txt>

          {/* Sliding Left/Right Mode Indicator Track */}
          <View
            style={[
              styles.row,
              styles.grow,
              {
                backgroundColor: c.wash,
                borderRadius: 16,
                padding: 3,
                gap: 2,
                justifyContent: 'center',
              },
            ]}>
            <View
              style={[
                styles.row,
                styles.center,
                {
                  flex: 1,
                  paddingVertical: 5,
                  paddingHorizontal: 6,
                  borderRadius: 13,
                  gap: 4,
                  backgroundColor: !isVoice ? dictateAccent : 'transparent',
                },
              ]}>
              <Icon name="chatbox-ellipses" size={13} color={!isVoice ? '#fff' : c.dim} />
              <Txt
                numberOfLines={1}
                style={{
                  fontSize: 11.5,
                  fontWeight: !isVoice ? '700' : '500',
                  color: !isVoice ? '#fff' : c.dim,
                }}>
                {t('Dyktuj', 'Dictate')}
              </Txt>
            </View>
            <View
              style={[
                styles.row,
                styles.center,
                {
                  flex: 1,
                  paddingVertical: 5,
                  paddingHorizontal: 6,
                  borderRadius: 13,
                  gap: 4,
                  backgroundColor: isVoice ? c.accent : 'transparent',
                },
              ]}>
              <Icon name="mic" size={13} color={isVoice ? '#fff' : c.dim} />
              <Txt
                numberOfLines={1}
                style={{
                  fontSize: 11.5,
                  fontWeight: isVoice ? '700' : '500',
                  color: isVoice ? '#fff' : c.dim,
                }}>
                {t('Głosówka', 'Voice')}
              </Txt>
            </View>
          </View>

          {/* Floating Glowing Sound-Reactive Orb tracking finger */}
          <Animated.View
            style={[
              styles.center,
              {
                width: 46,
                height: 46,
                transform: [{ translateX: dragX }, { translateY: dragY }],
              },
            ]}>
            <Animated.View
              style={{
                position: 'absolute',
                width: 52,
                height: 52,
                borderRadius: 26,
                backgroundColor: activeColor + '2E',
                transform: [{ scale: haloAnim }],
              }}
            />
            <View
              style={[
                styles.center,
                {
                  width: 44,
                  height: 44,
                  borderRadius: 22,
                  backgroundColor: activeColor,
                  shadowColor: activeColor,
                  shadowOffset: { width: 0, height: 4 },
                  shadowOpacity: 0.45,
                  shadowRadius: 10,
                  elevation: 8,
                },
              ]}>
              <Icon name={isVoice ? 'mic' : 'chatbox-ellipses'} size={21} color="#fff" />
            </View>
          </Animated.View>
        </Animated.View>
      )}

      {/* State 3: Locked Hands-Free Recording Capsule */}
      {phase === 'locked' && (
        <Animated.View
          style={{
            position: 'absolute',
            left: 8,
            right: 8,
            bottom: 4,
            minHeight: 54,
            zIndex: 28,
            borderRadius: 24,
            backgroundColor: c.paper,
            borderWidth: 1.25,
            borderColor: activeColor + '55',
            paddingHorizontal: 10,
            paddingVertical: 7,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 8,
            shadowColor: '#000',
            shadowOffset: { width: 0, height: 6 },
            shadowOpacity: dark ? 0.42 : 0.14,
            shadowRadius: 16,
            elevation: 10,
            opacity: hudAnim,
            transform: [{ scale: lockSnapAnim }],
          }}>
          {/* Tappable mode switch pill + lock badge */}
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('Przełącz tryb nagrywania', 'Switch capture mode')}
            onPress={() => {
              hapticTick(10);
              const next: CaptureMode = isVoice ? 'dictate' : 'voice';
              modeRef.current = next;
              setMode(next);
            }}
            style={[
              styles.row,
              {
                backgroundColor: activeSurface,
                paddingHorizontal: 9,
                paddingVertical: 6,
                borderRadius: 14,
                gap: 5,
              },
            ]}>
            <Animated.View
              style={{
                width: 7,
                height: 7,
                borderRadius: 4,
                backgroundColor: paused ? c.dim : activeColor,
                opacity: paused ? 0.6 : dotOpacity,
              }}
            />
            <Icon name={isVoice ? 'mic' : 'chatbox-ellipses'} size={14} color={activeColor} />
            <Icon name="lock-closed" size={11} color={activeColor} />
          </Pressable>

          {/* Live Scrolling Sound-Reactive Equalizer + Timer */}
          <View style={[styles.row, styles.grow, { gap: 2.5, height: 28, alignItems: 'center' }]}>
            {bars.map((lvl, idx) => (
              <View
                key={idx}
                style={{
                  flex: 1,
                  height: paused ? 4 : Math.max(4, Math.min(24, 4 + lvl * 20)),
                  borderRadius: 2,
                  backgroundColor: paused ? c.dim + '55' : activeColor + 'CC',
                }}
              />
            ))}
          </View>

          <View style={{ alignItems: 'flex-end' }}>
            <Txt style={{ fontSize: 13.5, fontWeight: '700', fontVariant: ['tabular-nums'] }}>
              {formatDuration(secs)}
            </Txt>
            {isVoice && secs >= 180 && (
              <Txt muted style={{ fontSize: 10, fontVariant: ['tabular-nums'] }}>
                {secs >= 5400 ? '12k' : '16k'} · ~{Math.max(0.5, (secs * 2) / 1024).toFixed(1)} MB
              </Txt>
            )}
          </View>

          {/* Trash / Pause / Done */}
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('Odrzuć', 'Discard')}
            onPress={confirmDiscardLocked}
            style={({ pressed }) => [
              styles.center,
              { width: 34, height: 34, borderRadius: 17, backgroundColor: c.wash, opacity: pressed ? 0.6 : 1 },
            ]}>
            <Icon name="trash-outline" size={17} color={c.dim} />
          </Pressable>

          <Pressable
            accessibilityRole="button"
            accessibilityLabel={paused ? t('Wznów', 'Resume') : t('Pauza', 'Pause')}
            onPress={togglePause}
            style={({ pressed }) => [
              styles.center,
              { width: 34, height: 34, borderRadius: 17, backgroundColor: c.wash, opacity: pressed ? 0.6 : 1 },
            ]}>
            <Icon name={paused ? 'play' : 'pause'} size={17} color={c.ink} />
          </Pressable>

          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('Zatrzymaj i zapisz', 'Stop and finish')}
            onPress={() => {
              hapticTick(12);
              void finishRecording(false, modeRef.current);
            }}
            style={({ pressed }) => [
              styles.center,
              {
                width: 38,
                height: 38,
                borderRadius: 19,
                backgroundColor: activeColor,
                opacity: pressed ? 0.72 : 1,
              },
            ]}>
            <Icon name="checkmark" size={20} color="#fff" />
          </Pressable>
        </Animated.View>
      )}

      {/* State 4: Finishing / Transcribing Dictation Capsule */}
      {(phase === 'finishing' || phase === 'transcribing') && (
        <Animated.View
          style={{
            position: 'absolute',
            left: 12,
            right: 12,
            bottom: 6,
            minHeight: 46,
            zIndex: 28,
            borderRadius: 23,
            backgroundColor: phase === 'transcribing' ? dictateTint : c.tint,
            borderWidth: 1,
            borderColor: (phase === 'transcribing' ? dictateAccent : c.accent) + '55',
            paddingHorizontal: 16,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 10,
            opacity: hudAnim,
          }}>
          <ActivityIndicator size="small" color={phase === 'transcribing' ? dictateAccent : c.accent} />
          <Txt numberOfLines={1} style={{ fontSize: 13.5, fontWeight: '600', color: c.ink, flex: 1 }}>
            {phase === 'finishing'
              ? t('Kompresowanie nagrania…', 'Compressing recording…')
              : whisper.kind === 'downloading'
                ? whisper.detail
                : t('Dyktowanie · rozpoznawanie mowy…', 'Dictation · transcribing speech…')}
          </Txt>
        </Animated.View>
      )}
    </>
  );

  return {
    trigger,
    overlay,
    active: phase !== 'idle',
    cancel: () => {
      if (phase === 'picker') setPhase('idle');
      else if (phase === 'holding' || phase === 'locked') void finishRecording(true, modeRef.current);
    },
  };
}
