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
  type LayoutChangeEvent,
} from 'react-native';
import { readAudio, removeCached } from './files';
import type { Media } from './model';
import { formatDuration } from './transcript';
import { Icon, Txt, styles, useUI } from './ui';
import { startLiveDictation } from './liveDictation';
import { onWhisperStatus, type WhisperStatus } from './whisperRuntime';

type Phase = 'idle' | 'picker' | 'holding' | 'locked' | 'finishing' | 'dictating' | 'finishingDictation';

const HOLD_DELAY_MS = 145;
const LOCK_DRAG_Y = 70;
const BAR_COUNT = 12;

export type VoiceCaptureProps = {
  disabled?: boolean;
  limit: number;
  onVoiceReady: (media: Media, recorded: boolean) => void;
  onDictationStart: () => void;
  onDictationReady: (text: string) => void;
  onActiveChange?: (active: boolean) => void;
};

/**
 * Apple-grade morphing microphone control for the mobile editor toolbar.
 * - Quick tap: morphs open a minimalist 2-option floating capsule (Voice Note / Dictation / Attach).
 * - Press & hold: immediately starts recording with sound-reactive waveform & floating orb.
 *   - Slide UP into the floating Padlock: locks recording hands-free.
 *   - Release without lock: finishes immediately.
 */
export function useVoiceCapture({
  disabled,
  limit,
  onVoiceReady,
  onDictationStart,
  onDictationReady,
  onActiveChange,
}: VoiceCaptureProps) {
  const { c, t, language, dark, reduced } = useUI();
  const dictateAccent = dark ? '#88a4ff' : '#4a66e0';
  const dictateTint = dark ? '#222a47' : '#edf1ff';

  const recorder = useAudioRecorder({
    ...RecordingPresets.HIGH_QUALITY,
    numberOfChannels: 1,
    sampleRate: 22050,
    bitRate: 24000,
    isMeteringEnabled: true,
  });
  const recState = useAudioRecorderState(recorder, 70);

  const [phase, setPhase] = useState<Phase>('idle');
  const [paused, setPaused] = useState(false);
  const [bars, setBars] = useState<number[]>(() => new Array(BAR_COUNT).fill(0.12));
  const [whisper, setWhisper] = useState<WhisperStatus>({ kind: 'idle' });
  const [lockProximity, setLockProximity] = useState(0);
  const [toolbarWidth, setToolbarWidth] = useState(360);
  const [micFrame, setMicFrame] = useState({ x: 290, width: 40 });

  const phaseRef = useRef<Phase>('idle');
  const pausedRef = useRef(false);
  const disabledRef = useRef(!!disabled);
  disabledRef.current = !!disabled;

  const durationMillisRef = useRef(0);
  durationMillisRef.current = recState.durationMillis || 0;

  const preparedRef = useRef(false);
  const startingRef = useRef(false);
  const cancelledStartRef = useRef(false);
  const pendingFinishRef = useRef<boolean | null>(null);
  const finishingRef = useRef(false);
  const attemptRef = useRef(0);
  const holdTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const pressStartMsRef = useRef(0);
  const recordStartMsRef = useRef(0);
  const gestureIdRef = useRef(0);
  const holdStartedGestureRef = useRef(-1);
  const dismissedPickerOnGrantRef = useRef(false);
  const lastHapticMsRef = useRef(0);
  const levelsRef = useRef<number[]>([]);
  const liveLevelRef = useRef(0.12);
  const mountedRef = useRef(true);

  const onVoiceRef = useRef(onVoiceReady);
  onVoiceRef.current = onVoiceReady;
  const dictationRef = useRef<ReturnType<typeof startLiveDictation> | undefined>(undefined);
  const dictationStop = useRef<Promise<void> | undefined>(undefined);
  const hasDictated = useRef(false);
  const onDictationStartRef = useRef(onDictationStart);
  onDictationStartRef.current = onDictationStart;
  const onDictateRef = useRef(onDictationReady);
  onDictateRef.current = onDictationReady;
  const onActiveRef = useRef(onActiveChange);
  onActiveRef.current = onActiveChange;
  const recorderRef = useRef(recorder);
  recorderRef.current = recorder;

  // Native-driver animated values
  const micScale = useRef(new Animated.Value(1)).current;
  const pickerAnim = useRef(new Animated.Value(0)).current;
  const hudAnim = useRef(new Animated.Value(0)).current;
  const lockRevealAnim = useRef(new Animated.Value(0)).current;
  const lockSnapAnim = useRef(new Animated.Value(1)).current;
  const dragX = useRef(new Animated.Value(0)).current;
  const dragY = useRef(new Animated.Value(0)).current;
  const pulseAnim = useRef(new Animated.Value(0)).current;
  const haloAnim = useRef(new Animated.Value(1)).current;

  const updatePhase = useCallback((next: Phase) => {
    phaseRef.current = next;
    setPhase(next);
  }, []);

  const updatePaused = useCallback((next: boolean) => {
    pausedRef.current = next;
    setPaused(next);
  }, []);

  const fireHaptic = useCallback((pattern: number | number[] = 12, force = false) => {
    const now = Date.now();
    if (!force && now - lastHapticMsRef.current < 55) return;
    lastHapticMsRef.current = now;
    try {
      Vibration.vibrate(pattern);
    } catch {
      // Ignore on devices without vibrator
    }
  }, []);

  useEffect(() => {
    onActiveRef.current?.(phase !== 'idle');
  }, [phase]);

  useEffect(() => {
    if (phase !== 'dictating' && phase !== 'finishingDictation') return;
    return onWhisperStatus(setWhisper);
  }, [phase]);

  useEffect(() => {
    if (reduced || (phase !== 'holding' && phase !== 'locked') || paused) {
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

  useEffect(() => {
    if (phase === 'picker') {
      Animated.spring(pickerAnim, {
        toValue: 1,
        tension: 320,
        friction: 22,
        useNativeDriver: true,
      }).start();
    } else {
      pickerAnim.setValue(0);
    }
  }, [phase, pickerAnim]);

  useEffect(() => {
    if (phase === 'holding' || phase === 'locked' || phase === 'finishing') {
      Animated.spring(hudAnim, {
        toValue: 1,
        tension: 300,
        friction: 22,
        useNativeDriver: true,
      }).start();
    } else {
      hudAnim.setValue(0);
    }
  }, [phase, hudAnim]);

  useEffect(() => {
    if (phase === 'holding') {
      Animated.spring(lockRevealAnim, {
        toValue: 1,
        tension: 280,
        friction: 20,
        useNativeDriver: true,
      }).start();
    } else {
      lockRevealAnim.setValue(0);
      setLockProximity(0);
    }
  }, [phase, lockRevealAnim]);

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

  const releaseRecorder = useCallback(async (save = false): Promise<string | null> => {
    const rec = recorderRef.current;
    let uri: string | null = null;
    try {
      uri = rec.uri;
      if (preparedRef.current) {
        preparedRef.current = false;
        await rec.stop();
        uri = rec.uri || uri;
      }
      return uri;
    } catch (error) {
      removeCached(uri);
      if (save) throw error;
      return null;
    } finally {
      recordStartMsRef.current = 0;
      await setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(() => {});
    }
  }, []);

  const resetToIdle = useCallback(() => {
    dragX.setValue(0);
    dragY.setValue(0);
    haloAnim.setValue(1);
    updatePaused(false);
    setBars(new Array(BAR_COUNT).fill(0.12));
    setLockProximity(0);
    updatePhase('idle');
  }, [dragX, dragY, haloAnim, updatePaused, updatePhase]);

  const finishRecording = useCallback(
    async (cancel: boolean) => {
      if (finishingRef.current) return;
      if (startingRef.current) {
        pendingFinishRef.current = cancel;
        if (cancel) cancelledStartRef.current = true;
        return;
      }
      finishingRef.current = true;
      ++attemptRef.current;

      const recordedSinceStart = recordStartMsRef.current > 0 ? Date.now() - recordStartMsRef.current : 0;
      const elapsedMs = Math.max(durationMillisRef.current, recordedSinceStart);

      if (cancel || !preparedRef.current) {
        try {
          removeCached(await releaseRecorder());
        } finally {
          finishingRef.current = false;
          if (mountedRef.current) resetToIdle();
        }
        return;
      }

      // Guard against Android MediaRecorder throwing RuntimeException on ultra-short (<480ms) clips
      if (recordedSinceStart > 0 && recordedSinceStart < 480) {
        await new Promise(resolve => setTimeout(resolve, 480 - recordedSinceStart));
      }

      const finalElapsedMs = Math.max(
        durationMillisRef.current,
        recordStartMsRef.current > 0 ? Date.now() - recordStartMsRef.current : elapsedMs,
      );

      updatePhase('finishing');
      try {
        const uri = await releaseRecorder(true);
        if (!uri) throw new Error(t('Nie udało się zapisać nagrania z mikrofonu.', 'Could not save the microphone recording.'));
        const durationSecs = Math.max(1, Math.round(finalElapsedMs / 1000));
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
        }, true);
        resetToIdle();
      } catch (err) {
        if (!mountedRef.current) return;
        resetToIdle();
        const detail = err instanceof Error && err.message ? err.message : '';
        Alert.alert(
          t('Głosówka', 'Voice note'),
          detail && detail !== 'audio' ? detail : t(
            'Nie można zapisać nagrania. Sprawdź limit 24 MiB na notatnik.',
            'Cannot save recording. Check the 24 MiB notebook limit.',
          ),
        );
      } finally {
        finishingRef.current = false;
      }
    },
    [limit, releaseRecorder, resetToIdle, t, updatePhase],
  );

  const startRecording = useCallback(
    async (startLocked: boolean) => {
      if (finishingRef.current || startingRef.current) return;
      const id = ++attemptRef.current;
      startingRef.current = true;
      cancelledStartRef.current = false;
      pendingFinishRef.current = null;
      recordStartMsRef.current = 0;
      levelsRef.current = [];
      updatePaused(false);
      setBars(new Array(BAR_COUNT).fill(0.14));
      updatePhase(startLocked ? 'locked' : 'holding');

      const aborted = () => !mountedRef.current || attemptRef.current !== id || cancelledStartRef.current;
      try {
        const perm = await requestRecordingPermissionsAsync();
        if (aborted()) {
          startingRef.current = false;
          if (mountedRef.current && phaseRef.current !== 'picker') resetToIdle();
          return;
        }
        if (!perm.granted) {
          startingRef.current = false;
          resetToIdle();
          Alert.alert(
            t('Brak dostępu do mikrofonu', 'Microphone permission needed'),
            t(
              'Zezwól aplikacji Sputnik na dostęp do mikrofonu w ustawieniach.',
              'Allow Sputnik to access the microphone in device settings.',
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
        await recorderRef.current.prepareToRecordAsync();
        preparedRef.current = true;
        if (aborted()) {
          startingRef.current = false;
          removeCached(await releaseRecorder());
          if (mountedRef.current) resetToIdle();
          return;
        }
        recordStartMsRef.current = Date.now();
        recorderRef.current.record();
        startingRef.current = false;

        const queued = pendingFinishRef.current as boolean | null;
        pendingFinishRef.current = null;
        if (queued !== null) {
          void finishRecording(queued);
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
    [finishRecording, releaseRecorder, resetToIdle, t, updatePaused, updatePhase],
  );

  const startDictation = useCallback(async () => {
    if (disabledRef.current || (phaseRef.current !== 'idle' && phaseRef.current !== 'picker')) return;
    const attempt = ++attemptRef.current;
    const current = () => mountedRef.current && attemptRef.current === attempt;
    updatePhase('dictating');
    setWhisper({ kind: 'idle' });
    hasDictated.current = false;
    const onError = (error: unknown) => {
      if (!current()) return;
      dictationRef.current = undefined;
      void setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(() => {});
      resetToIdle();
      Alert.alert(t('Dyktowanie', 'Dictation'), error instanceof Error ? error.message
        : t('Sprawdź dostęp do mikrofonu i spróbuj ponownie.', 'Check microphone access and try again.'));
    };
    try {
      const permission = await requestRecordingPermissionsAsync();
      if (!current()) return;
      if (!permission.granted) {
        resetToIdle();
        Alert.alert(t('Brak dostępu do mikrofonu', 'Microphone permission needed'),
          t('Zezwól aplikacji na dostęp do mikrofonu w ustawieniach.', 'Allow microphone access in Settings.'),
          permission.canAskAgain ? undefined : [
            { text: t('Anuluj', 'Cancel'), style: 'cancel' },
            { text: t('Ustawienia', 'Settings'), onPress: () => void Linking.openSettings().catch(() => {}) },
          ]);
        return;
      }
      await setAudioModeAsync({ allowsRecording: true, playsInSilentMode: true });
      if (!current()) {
        if (phaseRef.current === 'idle') void setAudioModeAsync({ allowsRecording: false }).catch(() => {});
        return;
      }
      onDictationStartRef.current();
      dictationRef.current = startLiveDictation(randomUUID(), language, text => {
        if (!current()) return;
        hasDictated.current = true;
        onDictateRef.current(text);
      }, onError);
    } catch (error) {
      onError(error);
    }
  }, [language, resetToIdle, t, updatePhase]);

  const finishDictation = useCallback(() => {
    if (dictationStop.current) return dictationStop.current;
    if (phaseRef.current !== 'dictating') return Promise.resolve();
    const session = dictationRef.current;
    if (!session) {
      ++attemptRef.current;
      resetToIdle();
      return Promise.resolve();
    }
    updatePhase('finishingDictation');
    const task = session.stop().then(async () => {
      if (dictationRef.current !== session) return;
      await setAudioModeAsync({ allowsRecording: false, playsInSilentMode: true }).catch(() => {});
      if (dictationRef.current !== session || !mountedRef.current) return;
      dictationRef.current = undefined;
      resetToIdle();
      if (!hasDictated.current) Alert.alert(t('Dyktowanie', 'Dictation'), t('Nie rozpoznano mowy.', 'No speech detected.'));
    }).finally(() => { dictationStop.current = undefined; });
    dictationStop.current = task;
    return task;
  }, [resetToIdle, t, updatePhase]);

  const pickAudioFile = useCallback(async () => {
    updatePhase('idle');
    try {
      const result = await DocumentPicker.getDocumentAsync({ type: 'audio/*', copyToCacheDirectory: true });
      if (result.canceled || !result.assets.length) return;
      const item = result.assets[0];
      updatePhase('finishing');
      const file = await readAudio(item.uri, limit, item.mimeType || 'audio/mp4');
      if (!mountedRef.current) return;
      onVoiceRef.current({
        id: randomUUID(),
        kind: 'audio',
        title: (item.name || t('Głosówka', 'Voice note')).replace(/\.[^.]+$/, '').slice(0, 120),
        files: [file],
        peaks: [],
        recordedAt: Date.now(),
      }, false);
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
  }, [limit, resetToIdle, t, updatePhase]);

  const finishRecRef = useRef(finishRecording);
  finishRecRef.current = finishRecording;
  const startRecRef = useRef(startRecording);
  startRecRef.current = startRecording;

  // App backgrounding pauses long locked lectures instead of discarding them.
  useEffect(() => {
    const sub = AppState.addEventListener('change', next => {
      if (next === 'background') {
        if (phaseRef.current === 'dictating') {
          void finishDictation();
        } else if (preparedRef.current && phaseRef.current === 'holding') {
          void finishRecRef.current(true);
        } else if (preparedRef.current && phaseRef.current === 'locked' && !pausedRef.current) {
          try {
            recorderRef.current.pause();
            updatePaused(true);
          } catch {
            // Ignore OS pause refusal
          }
        }
      }
    });
    return () => sub.remove();
  }, [finishDictation, updatePaused]);

  // Strict mount-only lifecycle cleanup — NEVER tie this to recState.durationMillis!
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      clearTimeout(holdTimerRef.current);
      ++attemptRef.current;
      const session = dictationRef.current;
      dictationRef.current = undefined;
      if (session) void session.cancel();
      void releaseRecorder().then(removeCached);
    };
  }, [releaseRecorder]);

  const panResponder = useMemo(
    () =>
      PanResponder.create({
        onStartShouldSetPanResponder: () =>
          !disabledRef.current && (phaseRef.current === 'idle' || phaseRef.current === 'picker'),
        onMoveShouldSetPanResponder: () =>
          !disabledRef.current && (phaseRef.current === 'idle' || phaseRef.current === 'holding'),
        onPanResponderTerminationRequest: () => false,
        onShouldBlockNativeResponder: () => true,
        onPanResponderGrant: () => {
          if (disabledRef.current) return;
          if (phaseRef.current === 'picker') {
            dismissedPickerOnGrantRef.current = true;
            updatePhase('idle');
            return;
          }
          dismissedPickerOnGrantRef.current = false;
          const gid = ++gestureIdRef.current;
          holdStartedGestureRef.current = -1;
          pressStartMsRef.current = Date.now();
          dragX.setValue(0);
          dragY.setValue(0);
          Animated.spring(micScale, { toValue: 0.9, tension: 320, friction: 18, useNativeDriver: true }).start();

          clearTimeout(holdTimerRef.current);
          holdTimerRef.current = setTimeout(() => {
            if (
              gestureIdRef.current === gid &&
              phaseRef.current === 'idle' &&
              holdStartedGestureRef.current !== gid
            ) {
              holdStartedGestureRef.current = gid;
              fireHaptic(14, true);
              Animated.spring(micScale, { toValue: 1.1, tension: 260, friction: 16, useNativeDriver: true }).start();
              void startRecRef.current(false);
            }
          }, HOLD_DELAY_MS);
        },
        onPanResponderMove: (_evt, g) => {
          if (disabledRef.current || dismissedPickerOnGrantRef.current) return;
          const gid = gestureIdRef.current;
          const dist = Math.hypot(g.dx, g.dy);

          // Promote immediately when user starts dragging (at most once per gesture!)
          if (phaseRef.current === 'idle' && dist > 10 && holdStartedGestureRef.current !== gid) {
            clearTimeout(holdTimerRef.current);
            holdStartedGestureRef.current = gid;
            fireHaptic(14, true);
            Animated.spring(micScale, { toValue: 1.1, tension: 260, friction: 16, useNativeDriver: true }).start();
            void startRecRef.current(false);
            return;
          }
          if (phaseRef.current !== 'holding') return;

          const clampedX = Math.max(-90, Math.min(28, g.dx * 0.72));
          const clampedY = Math.max(-LOCK_DRAG_Y - 10, Math.min(8, g.dy * 0.85));
          dragX.setValue(clampedX);
          dragY.setValue(clampedY);

          // Up slides onto padlock and locks hands-free recording
          const prox = Math.max(0, Math.min(1, -g.dy / LOCK_DRAG_Y));
          setLockProximity(prox);
          if (g.dy <= -LOCK_DRAG_Y) {
            updatePhase('locked');
            fireHaptic([0, 12, 32, 16], true);
            dragX.setValue(0);
            dragY.setValue(0);
            Animated.sequence([
              Animated.spring(lockSnapAnim, { toValue: 1.16, tension: 340, friction: 15, useNativeDriver: true }),
              Animated.spring(lockSnapAnim, { toValue: 1, tension: 260, friction: 18, useNativeDriver: true }),
            ]).start();
          }
        },
        onPanResponderRelease: () => {
          clearTimeout(holdTimerRef.current);
          Animated.spring(micScale, { toValue: 1, tension: 280, friction: 20, useNativeDriver: true }).start();
          if (dismissedPickerOnGrantRef.current) {
            dismissedPickerOnGrantRef.current = false;
            return;
          }
          if (phaseRef.current === 'idle') {
            fireHaptic(8);
            updatePhase('picker');
            return;
          }
          if (phaseRef.current === 'holding') {
            const heldMs = Date.now() - pressStartMsRef.current;
            if (heldMs < 240) {
              void finishRecRef.current(true);
            } else {
              void finishRecRef.current(false);
            }
          }
        },
        onPanResponderTerminate: () => {
          clearTimeout(holdTimerRef.current);
          dismissedPickerOnGrantRef.current = false;
          Animated.spring(micScale, { toValue: 1, tension: 280, friction: 20, useNativeDriver: true }).start();
          if (phaseRef.current === 'holding') {
            void finishRecRef.current(true);
          }
        },
      }),
    [dragX, dragY, fireHaptic, lockSnapAnim, micScale, updatePhase],
  );

  const dismissPicker = useCallback(() => {
    if (phaseRef.current === 'picker') updatePhase('idle');
  }, [updatePhase]);

  const confirmDiscardLocked = useCallback(() => {
    const secs = Math.floor(durationMillisRef.current / 1000);
    if (secs >= 15) {
      Alert.alert(
        t('Odrzucić nagranie?', 'Discard recording?'),
        `${formatDuration(secs)}`,
        [
          { text: t('Zostaw', 'Keep'), style: 'cancel' },
          {
            text: t('Odrzuć', 'Discard'),
            style: 'destructive',
            onPress: () => void finishRecording(true),
          },
        ],
      );
    } else {
      void finishRecording(true);
    }
  }, [finishRecording, t]);

  const togglePause = useCallback(() => {
    if (pausedRef.current) {
      recorderRef.current.record();
      updatePaused(false);
    } else {
      recorderRef.current.pause();
      updatePaused(true);
    }
  }, [updatePaused]);

  const onMicLayout = useCallback((e: LayoutChangeEvent) => {
    const { x, width } = e.nativeEvent.layout;
    setMicFrame(prev => (Math.abs(prev.x - x) < 1 && Math.abs(prev.width - width) < 1 ? prev : { x, width }));
  }, []);

  const onToolbarLayout = useCallback((e: LayoutChangeEvent) => {
    const { width, x } = e.nativeEvent.layout;
    const w = width + x;
    setToolbarWidth(prev => (Math.abs(prev - w) < 1 ? prev : w));
  }, []);

  const activeColor = c.accent;
  const secs = Math.floor((recState.durationMillis || 0) / 1000);
  const dotOpacity = pulseAnim.interpolate({ inputRange: [0, 1], outputRange: [1, 0.28] });

  // Center the floating padlock above the mic button cleanly regardless of keyboard-dismiss icon
  const micCenterFromRight = Math.max(24, toolbarWidth - (micFrame.x + micFrame.width / 2));
  const lockRight = Math.max(12, Math.round(micCenterFromRight - 24));

  const trigger = (
    <Animated.View
      onLayout={onMicLayout}
      {...panResponder.panHandlers}
      accessibilityRole="button"
      accessibilityLabel={t('Mikrofon', 'Microphone')}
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

  // Mounted in full-screen overlay layer inside Editor so Android never clips touches outside toolbar bounds!
  const overlay = phase === 'idle' ? null : (
    <View pointerEvents="box-none" style={[StyleSheet.absoluteFill, { zIndex: 40 }]}>
      {/* Tap-outside backdrop for picker */}
      {phase === 'picker' && (
        <Pressable
          accessibilityLabel={t('Zamknij', 'Close')}
          onPress={dismissPicker}
          style={[StyleSheet.absoluteFill, { backgroundColor: '#00000018' }]}
        />
      )}

      {/* Quick-Tap Floating 2-Mode Apple Capsule */}
      {phase === 'picker' && (
        <Animated.View
          style={{
            position: 'absolute',
            right: 12,
            bottom: 58,
            backgroundColor: c.paper,
            borderRadius: 22,
            borderWidth: StyleSheet.hairlineWidth,
            borderColor: c.line,
            padding: 8,
            width: 288,
            shadowColor: '#000',
            shadowOffset: { width: 0, height: 10 },
            shadowOpacity: dark ? 0.45 : 0.16,
            shadowRadius: 22,
            elevation: 14,
            opacity: pickerAnim,
            transform: [
              { translateY: pickerAnim.interpolate({ inputRange: [0, 1], outputRange: [14, 0] }) },
              { scale: pickerAnim.interpolate({ inputRange: [0, 1], outputRange: [0.92, 1] }) },
            ],
          }}>
          <View style={[styles.row, { gap: 8 }]}>
            <Pressable
              accessibilityRole="button"
              onPress={() => {
                fireHaptic(12, true);
                void startRecording(true);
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
                fireHaptic(12, true);
                void startDictation();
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
                <Txt muted style={{ fontSize: 11.5 }}>{t('Tekst na żywo', 'Live text')}</Txt>
              </View>
            </Pressable>

            <Pressable
              accessibilityRole="button"
              accessibilityLabel={t('Dodaj plik audio', 'Attach audio file')}
              onPress={() => void pickAudioFile()}
              style={({ pressed }) => [
                styles.center,
                {
                  width: 42,
                  alignSelf: 'stretch',
                  borderRadius: 16,
                  backgroundColor: c.wash,
                  opacity: pressed ? 0.65 : 1,
                },
              ]}>
              <Icon name="attach" size={19} color={c.ink} />
            </Pressable>
          </View>
        </Animated.View>
      )}

      {/* Floating Slide-Up Padlock Track (while holding) */}
      {phase === 'holding' && (
        <Animated.View
          pointerEvents="none"
          style={{
            position: 'absolute',
            right: lockRight,
            bottom: 66,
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
            elevation: 12,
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
                backgroundColor: lockProximity > 0.6 ? activeColor : c.tint,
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

      {/* Active Morphing Hold Capsule + Sound-Reactive Orb */}
      {phase === 'holding' && (
        <Animated.View
          pointerEvents="none"
          style={{
            position: 'absolute',
            left: 8,
            right: 8,
            bottom: 4,
            minHeight: 50,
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
            elevation: 12,
            opacity: hudAnim,
            transform: [{ scale: hudAnim.interpolate({ inputRange: [0, 1], outputRange: [0.92, 1] }) }],
          }}>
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

          <View style={styles.grow} />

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
              <Icon name="mic" size={21} color="#fff" />
            </View>
          </Animated.View>
        </Animated.View>
      )}

      {/* Locked Hands-Free Recording Capsule */}
      {phase === 'locked' && (
        <Animated.View
          style={{
            position: 'absolute',
            left: 8,
            right: 8,
            bottom: 4,
            minHeight: 52,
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
            elevation: 14,
            opacity: hudAnim,
            transform: [{ scale: lockSnapAnim }],
          }}>
          <View
            style={[
              styles.row,
              {
                backgroundColor: c.tint,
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
            <Icon name="mic" size={14} color={activeColor} />
            <Icon name="lock-closed" size={11} color={activeColor} />
          </View>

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
            {secs >= 180 && (
              <Txt muted style={{ fontSize: 10, fontVariant: ['tabular-nums'] }}>
                {secs >= 5400 ? '12k' : '16k'} · ~{Math.max(0.5, (secs * 2) / 1024).toFixed(1)} MB
              </Txt>
            )}
          </View>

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
              fireHaptic(12, true);
              void finishRecording(false);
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

      {(phase === 'dictating' || phase === 'finishingDictation') && (
        <View style={[styles.row, {
          position: 'absolute', right: 12, bottom: 6, minHeight: 44, gap: 8,
          paddingHorizontal: 10, borderRadius: 22, backgroundColor: dictateTint,
          borderWidth: StyleSheet.hairlineWidth, borderColor: dictateAccent + '55',
        }]}>
          <Icon name="chatbox-ellipses" size={17} color={dictateAccent} />
          <Txt numberOfLines={1} style={{ maxWidth: 180, color: c.ink, fontWeight: '600' }}>
            {whisper.kind === 'downloading' ? `Whisper · ${whisper.progress}%`
              : phase === 'dictating' ? t('Dyktowanie', 'Dictation') : t('Kończenie…', 'Finishing…')}
          </Txt>
          {phase === 'dictating' ? <Pressable accessibilityRole="button"
            accessibilityLabel={t('Zatrzymaj dyktowanie', 'Stop dictation')}
            onPress={() => void finishDictation()}
            style={[styles.center, { width: 38, height: 38, borderRadius: 19, backgroundColor: c.paper }]}>
            <Icon name="stop" size={15} color={dictateAccent} />
          </Pressable> : <ActivityIndicator size="small" color={dictateAccent} />}
        </View>
      )}

      {/* Voice note compression */}
      {phase === 'finishing' && (
        <Animated.View
          style={{
            position: 'absolute',
            left: 12,
            right: 12,
            bottom: 6,
            minHeight: 46,
            borderRadius: 23,
            backgroundColor: c.tint,
            borderWidth: 1,
            borderColor: c.accent + '55',
            paddingHorizontal: 16,
            flexDirection: 'row',
            alignItems: 'center',
            gap: 10,
            elevation: 14,
            opacity: hudAnim,
          }}>
          <ActivityIndicator size="small" color={c.accent} />
          <Txt numberOfLines={1} style={{ fontSize: 13.5, fontWeight: '600', color: c.ink, flex: 1 }}>
            {t('Kompresowanie nagrania…', 'Compressing recording…')}
          </Txt>
        </Animated.View>
      )}
    </View>
  );

  return {
    trigger,
    overlay,
    onToolbarLayout,
    startVoice: () => {
      if (!disabledRef.current && phaseRef.current === 'idle') void startRecording(true);
    },
    startDictation,
    finishDictation,
    dictating: phase === 'dictating' || phase === 'finishingDictation',
    active: phase !== 'idle',
    cancel: () => {
      if (phaseRef.current === 'picker') updatePhase('idle');
      else if (phaseRef.current === 'dictating') void finishDictation();
      else if (phaseRef.current === 'holding' || phaseRef.current === 'locked') {
        void finishRecording(true);
      }
    },
  };
}
