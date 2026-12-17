import * as SecureStore from 'expo-secure-store';
import { useEffect, useRef, useState } from 'react';
import { ActivityIndicator, Alert, Animated, AppState, Keyboard, StyleSheet, Switch, View, type TextInput } from 'react-native';
import type { Book, Mutate, Note } from './model';
import { PinDot, VaultKey, VaultLock, usePrivacyColors } from './Privacy';
import { Button, Field, Icon, Segments, Sheet, Txt, styles, useUI } from './ui';

const deviceAuth: SecureStore.SecureStoreOptions = {
  requireAuthentication: true,
  keychainService: 'pl.notatnik.app.private',
  keychainAccessible: SecureStore.WHEN_PASSCODE_SET_THIS_DEVICE_ONLY,
};
const keyRows = [['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9'], ['', '0', 'delete']];

export function UnlockSheet({ book, protect, mutate, close }: {
  book: Book; protect?: Note; mutate: Mutate; close: () => void;
}) {
  const { c, t, reduced } = useUI();
  const p = usePrivacyColors();
  const [first] = useState(!book.protected);
  const [method, setMethod] = useState<'password' | 'pin'>(book.pinLength ? 'pin' : 'password');
  const [value, setValue] = useState('');
  const [confirm, setConfirm] = useState('');
  const [initialPin, setInitialPin] = useState('');
  const [error, setError] = useState('');
  const [status, setStatus] = useState<'idle' | 'busy' | 'open' | 'protected'>('idle');
  const [remember, setRemember] = useState(false);
  const [enabled, setEnabled] = useState(false);
  const [available] = useState(() => SecureStore.canUseBiometricAuthentication());
  const live = useRef(true);
  const pending = useRef(false);
  const pin = useRef('');
  const confirmationField = useRef<TextInput>(null);
  const closeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const shake = useRef(new Animated.Value(0)).current;
  const key = `book.${book.id}`;
  const flag = `enabled.${key}`;
  const pinMode = method === 'pin';
  const pinLength = first ? 6 : book.pinLength ?? undefined;
  const autoSubmit = pinLength !== undefined && pinLength <= 12;
  const busy = status !== 'idle';

  useEffect(() => {
    live.current = true;
    if (!first) SecureStore.getItemAsync(flag).then(v => {
      if (live.current) setEnabled(v === '1');
    }).catch(() => {});
    return () => { live.current = false; clearTimeout(closeTimer.current); };
  }, [flag, first]);

  function enterPin(next: string) {
    pin.current = next;
    setValue(next);
  }

  function showError(message: string) {
    setError(message);
    if (pinMode) enterPin('');
    if (!reduced) {
      shake.stopAnimation();
      shake.setValue(0);
      Animated.sequence([-8, 6, -4, 2, 0].map(toValue =>
        Animated.timing(shake, { toValue, duration: 42, useNativeDriver: true })
      )).start();
    }
  }

  async function forget() {
    if (pending.current) return;
    pending.current = true;
    setStatus('busy');
    try {
      await SecureStore.deleteItemAsync(key, deviceAuth);
      await SecureStore.deleteItemAsync(flag);
      if (live.current) setEnabled(false);
    } catch {
      if (live.current) showError(t('Nie udało się usunąć zapisanego dostępu.', 'Could not remove biometric access.'));
    } finally {
      pending.current = false;
      if (live.current) setStatus('idle');
    }
  }

  async function unlock(candidate: string, biometric = false) {
    if (pending.current) return;
    pending.current = true;
    setStatus('busy');
    setError('');
    Keyboard.dismiss();
    let opened = false;
    try {
      const secret = biometric ? await SecureStore.getItemAsync(key, {
        ...deviceAuth, authenticationPrompt: t('Otwórz prywatne notatki', 'Open private notes'),
      }) : candidate;
      if (!live.current || AppState.currentState === 'background') return;
      if (!secret) throw new Error();
      const result = await mutate({ op: 'unlock', bookId: book.id, password: secret }, true);
      if (!live.current) return;
      if (!result?.books.some(b => b.id === book.id && b.unlocked)) {
        showError(pinMode ? t('Nie udało się odblokować. Sprawdź PIN.', 'Could not unlock. Check your PIN.')
          : t('Nie udało się odblokować. Sprawdź hasło.', 'Could not unlock. Check your password.'));
        return;
      }
      if (!biometric && remember) {
        try {
          await SecureStore.setItemAsync(key, secret, deviceAuth);
          await SecureStore.setItemAsync(flag, '1');
        } catch {
          if (live.current) Alert.alert(t('Odblokowano bez biometrii', 'Unlocked without biometrics'),
            t('Nie udało się zapisać dostępu na urządzeniu.', 'Could not save biometric access on this device.'));
        }
      }
      if (!live.current || AppState.currentState !== 'active') return;
      if (protect) {
        const protectedNote = await mutate({ op: 'protect', id: protect.id, revision: protect.revision, hidden: true });
        if (!protectedNote) {
          if (live.current) close();
          return;
        }
      }
      if (!live.current) return;
      opened = true;
      enterPin('');
      setConfirm('');
      setInitialPin('');
      setStatus(protect ? 'protected' : 'open');
      if (reduced) close();
      else closeTimer.current = setTimeout(close, 340);
    } catch {
      if (live.current && AppState.currentState === 'active') showError(biometric
        ? t('Nie udało się użyć biometrii. Wpisz PIN lub hasło.', 'Biometrics unavailable. Enter your PIN or password.')
        : t('Nie udało się otworzyć sejfu. Spróbuj ponownie.', 'Could not open the vault. Try again.'));
    } finally {
      if (!opened) {
        pending.current = false;
        if (live.current) setStatus('idle');
      }
    }
  }

  function pressDigit(digit: string) {
    if (pending.current) return;
    setError('');
    if (digit === 'delete') {
      enterPin(pin.current.slice(0, -1));
      return;
    }
    const next = pin.current + digit;
    if (next.length > (pinLength ?? 1024)) return;
    enterPin(next);
    if (!autoSubmit || next.length !== pinLength) return;
    if (first && !initialPin) {
      setInitialPin(next);
      enterPin('');
    } else if (first && next !== initialPin) {
      showError(t('Kody PIN się różnią. Powtórz PIN.', 'The PINs differ. Enter the PIN again.'));
    } else {
      void unlock(next);
    }
  }

  function changeMethod(next: 'password' | 'pin') {
    if (next === method || pending.current) return;
    Keyboard.dismiss();
    enterPin('');
    setConfirm('');
    setInitialPin('');
    setError('');
    setMethod(next);
  }

  const title = status === 'open' ? t('Odblokowano', 'Unlocked')
    : status === 'protected' ? t('Notatka jest prywatna', 'Note is private')
    : first ? t('Chroń prywatne notatki', 'Protect private notes') : t('Odblokuj prywatne notatki', 'Unlock private notes');
  const pinPrompt = first
    ? initialPin ? t('Powtórz PIN', 'Confirm PIN') : t('Ustaw 6-cyfrowy PIN', 'Set a 6-digit PIN')
    : t('Wpisz PIN', 'Enter PIN');
  const invalidPassword = !value || (first && (Array.from(value.trim()).length < 8 || value !== confirm));
  const unlockLabel = first ? t('Ustaw i odblokuj', 'Set and unlock') : t('Odblokuj', 'Unlock');
  const passwordPlaceholder = !first && !book.pinLength ? t('Hasło lub PIN', 'Password or PIN') : t('Hasło', 'Password');

  return <Sheet close={() => { if (!pending.current) close(); }}>
    <View style={vaultStyles.content}>
      <View style={vaultStyles.hero}>
        <View style={[styles.center, vaultStyles.emblem, { backgroundColor: p.badge }]}>
          <VaultLock open={status === 'open'} size={34} color={p.ink} />
        </View>
        <Txt accessibilityRole="header" style={[styles.heading, vaultStyles.centered]}>{title}</Txt>
        <Txt muted numberOfLines={1} style={[styles.small, vaultStyles.centered]}>{book.name}</Txt>
      </View>
      <View pointerEvents={busy ? 'none' : 'auto'} style={vaultStyles.form}>
        <Segments items={[[ 'password', t('Hasło', 'Password') ], ['pin', 'PIN']]}
          value={method} onChange={changeMethod} disabled={busy} />
        <Animated.View style={[vaultStyles.form, { transform: [{ translateX: shake }] }]}>
          {pinMode ? <>
            <Txt muted style={[styles.small, vaultStyles.centered]}>{pinPrompt}</Txt>
            <View accessible accessibilityLabel={t(`Wpisano cyfr: ${value.length}`, `Digits entered: ${value.length}`)}
              style={[styles.row, vaultStyles.dots]}>
              {Array.from({ length: autoSubmit ? pinLength : 6 }, (_, index) =>
                <PinDot key={index} color={error ? c.accent : p.ink} filled={index < value.length} />)}
              {!autoSubmit && value.length > 6 && <Txt muted>+{value.length - 6}</Txt>}
            </View>
          </> : <>
            <Field secureTextEntry autoCapitalize="none" autoCorrect={false} autoComplete="off" editable={!busy} value={value}
              accessibilityLabel={passwordPlaceholder} placeholder={passwordPlaceholder}
              returnKeyType={first ? 'next' : 'go'} submitBehavior={first ? 'submit' : 'blurAndSubmit'}
              onChangeText={next => { setValue(next); setError(''); }}
              onSubmitEditing={() => {
                if (first) confirmationField.current?.focus();
                else if (!invalidPassword) void unlock(value);
              }} />
            {first && <Field inputRef={confirmationField} secureTextEntry autoCapitalize="none" autoCorrect={false}
              autoComplete="off" editable={!busy} value={confirm} returnKeyType="go"
              accessibilityLabel={t('Powtórz hasło', 'Repeat password')} placeholder={t('Powtórz hasło', 'Repeat password')}
              onChangeText={next => { setConfirm(next); setError(''); }}
              onSubmitEditing={() => { if (!invalidPassword) void unlock(value); }} />}
          </>}
        </Animated.View>
        {pinMode && <View style={vaultStyles.keypad}>
          {keyRows.map(row => <View key={row[0]} style={[styles.row, vaultStyles.keyRow]}>
            {row.map(digit => digit ? <VaultKey key={digit}
              label={digit === 'delete' ? t('Usuń cyfrę', 'Delete digit') : digit}
              disabled={busy || (digit === 'delete' && !value)} onPress={() => pressDigit(digit)}>
              {digit === 'delete' ? <Icon name="backspace-outline" size={22} color={c.dim} />
                : <Txt allowFontScaling={false} style={vaultStyles.digit}>{digit}</Txt>}
            </VaultKey> : <View key="empty" style={styles.grow} />)}
          </View>)}
        </View>}
        <View style={vaultStyles.feedback}>
          {status === 'busy' ? <ActivityIndicator accessibilityLabel={t('Odblokowywanie', 'Unlocking')} color={p.ink} />
            : !!error ? <Txt accessibilityRole="alert" accessibilityLiveRegion="polite"
              style={[styles.small, vaultStyles.centered, { color: c.accent }]}>{error}</Txt>
            : first && status === 'idle' ? <Txt muted style={[styles.small, vaultStyles.centered]}>
              {pinMode ? t('PIN-u nie można odzyskać.', 'PINs cannot be recovered.')
                : t('Co najmniej 8 znaków. Hasła nie można odzyskać.', 'At least 8 characters. Passwords cannot be recovered.')}
            </Txt> : null}
        </View>
        {(!pinMode || !autoSubmit) && <Button solid label={unlockLabel}
          disabled={busy || (pinMode ? value.length < (pinLength ?? 6) : invalidPassword)}
          onPress={() => void unlock(value)} />}
        {enabled && available && <Button icon="finger-print" active label={t('Użyj biometrii', 'Use biometrics')}
          disabled={busy} onPress={() => void unlock('', true)} />}
        {enabled ? <Button quiet label={t('Usuń dostęp biometryczny', 'Remove biometric access')} disabled={busy} onPress={forget} />
          : available && <View style={styles.row}>
            <Txt muted style={[styles.grow, styles.small]}>{t('Odblokowuj biometrią', 'Unlock with biometrics')}</Txt>
            <Switch accessibilityLabel={t('Odblokowuj biometrią', 'Unlock with biometrics')}
              disabled={busy} value={remember} onValueChange={setRemember} trackColor={{ true: c.accent }} />
          </View>}
      </View>
    </View>
  </Sheet>;
}

const vaultStyles = StyleSheet.create({
  content: { width: '100%', maxWidth: 340, alignSelf: 'center', gap: 16 },
  hero: { alignItems: 'center', gap: 4 },
  centered: { textAlign: 'center' },
  emblem: { width: 64, height: 64, borderRadius: 24, marginBottom: 8 },
  form: { gap: 8 },
  dots: { justifyContent: 'center', minHeight: 28, gap: 13, flexWrap: 'wrap' },
  feedback: { minHeight: 20, justifyContent: 'center' },
  keypad: { width: '100%', maxWidth: 234, alignSelf: 'center', gap: 7 },
  keyRow: { gap: 10 },
  digit: { fontSize: 25, fontVariant: ['tabular-nums'], fontWeight: '500' },
});
