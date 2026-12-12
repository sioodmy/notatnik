import * as SecureStore from 'expo-secure-store';
import { useEffect, useRef, useState } from 'react';
import { Alert, AppState, Share, Switch, View } from 'react-native';
import { execute } from './native';
import { isLocalAddress, type Book, type Mutate, type Note } from './model';
import { Button, Field, Group, Row, Segments, Sheet, Txt, styles, useUI } from './ui';

const deviceAuth: SecureStore.SecureStoreOptions = {
  requireAuthentication: true,
  keychainService: 'pl.notatnik.app.private',
  keychainAccessible: SecureStore.WHEN_PASSCODE_SET_THIS_DEVICE_ONLY,
};

export function UnlockSheet({ book, protect, mutate, close }: {
  book: Book; protect?: Note; mutate: Mutate; close: () => void;
}) {
  const { c, t } = useUI();
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [remember, setRemember] = useState(false);
  const [enabled, setEnabled] = useState(false);
  const [busy, setBusy] = useState(false);
  const [available] = useState(() => SecureStore.canUseBiometricAuthentication());
  const [error, setError] = useState('');
  const live = useRef(true);
  const key = `book.${book.id}`;
  const flag = `enabled.${key}`;
  const first = !book.protected;
  const invalid = !password || (first && (password !== confirm || (password.length < 8 && !/^\d{6}$/.test(password))));
  useEffect(() => {
    live.current = true;
    if (!first) SecureStore.getItemAsync(flag).then(v => setEnabled(v === '1')).catch(() => {});
    return () => { live.current = false; };
  }, [flag, first]);
  async function forget() {
    try {
      await SecureStore.deleteItemAsync(key, deviceAuth);
      await SecureStore.deleteItemAsync(flag);
      setEnabled(false);
    } catch {
      setError(t('Nie usunięto hasła z urządzenia. Spróbuj ponownie.', 'Could not remove the saved password. Try again.'));
    }
  }
  async function unlock(biometric = false) {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      const secret = biometric ? await SecureStore.getItemAsync(key, {
        ...deviceAuth, authenticationPrompt: t('Otwórz prywatne notatki', 'Open private notes'),
      }) : password;
      if (!secret) throw new Error('biometric');
      if (!live.current || AppState.currentState === 'background') return;
      const result = await mutate({ op: 'unlock', bookId: book.id, password: secret });
      if (!result || !live.current) return;
      if (!biometric && remember) {
        try {
          await SecureStore.setItemAsync(key, secret, deviceAuth);
          await SecureStore.setItemAsync(flag, '1');
        } catch {
          Alert.alert(t('Odblokowano bez biometrii', 'Unlocked without biometrics'), t('Nie udało się zapisać hasła na urządzeniu.', 'The password could not be saved on this device.'));
        }
      }
      if (!live.current || AppState.currentState !== 'active') return;
      if (protect) await mutate({ op: 'protect', id: protect.id, revision: protect.revision, hidden: true });
      close();
    } catch {
      setError(t('Biometria niedostępna lub anulowana. Wpisz hasło.', 'Biometrics unavailable or canceled. Enter your password.'));
    } finally {
      setBusy(false);
    }
  }
  return <Sheet title={first ? t('Chroń notatki', 'Protect notes') : t('Odblokuj', 'Unlock')} close={() => { if (!busy) close(); }}>
    <Txt style={{ fontWeight: '600' }}>{book.name}</Txt>
    <Txt muted style={styles.small}>{first
      ? t('Ustaw osobne hasło (min. 8 znaków) lub 6-cyfrowy PIN. Silne hasło jest bezpieczniejsze. Nie można go odzyskać.', 'Set a separate password (8+ characters) or a 6-digit PIN. A strong password is safer. There is no recovery.')
      : t('Prywatne notatki zablokują się w tle lub po 5 minutach bezczynności.', 'Private notes lock in the background or after 5 idle minutes.')}</Txt>
    {enabled && available && <Button active icon="finger-print" disabled={busy} label={t('Użyj biometrii', 'Use biometrics')} onPress={() => unlock(true)} />}
    <Field secureTextEntry autoCapitalize="none" autoCorrect={false} autoComplete="off" editable={!busy} value={password}
      placeholder={t('Hasło lub PIN', 'Password or PIN')} onChangeText={setPassword} />
    {first && <Field secureTextEntry autoCapitalize="none" autoCorrect={false} autoComplete="off" editable={!busy} value={confirm}
      placeholder={t('Powtórz hasło lub PIN', 'Repeat password or PIN')} onChangeText={setConfirm} />}
    {enabled ? <Button quiet icon="trash-outline" label={t('Usuń zapisane hasło', 'Forget saved password')} disabled={busy} onPress={forget} />
      : available && <View style={styles.row}>
        <Txt style={[styles.grow, styles.small]}>{t('Zapisz na tym urządzeniu i wymagaj biometrii', 'Save on this device with biometric protection')}</Txt>
        <Switch disabled={busy} value={remember} onValueChange={setRemember} trackColor={{ true: c.accent }} />
      </View>}
    {!!error && <Txt style={{ color: c.accent }}>{error}</Txt>}
    <Button solid icon="lock-open-outline" label={first ? t('Ustaw i otwórz', 'Set and open') : t('Odblokuj', 'Unlock')} disabled={busy || invalid} onPress={() => unlock()} />
  </Sheet>;
}

export function JoinSheet({ mutate, close, select }: { mutate: Mutate; close: () => void; select: (id: string) => void }) {
  const { t } = useUI();
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  async function join() {
    setBusy(true);
    const result = await mutate({ op: 'join', invite: code.trim() });
    setBusy(false);
    if (result?.createdId) select(result.createdId);
  }
  return <Sheet title={t('Dołącz do notatnika', 'Join notebook')} close={close}>
    <Txt muted>{t('Otwórz Notatnik na obu urządzeniach w tej samej sieci LAN lub Tailscale. Wklej prywatne zaproszenie od zaufanej osoby.', 'Open Notatnik on both devices on the same LAN or Tailscale network. Paste a private invitation from a trusted person.')}</Txt>
    <Field autoCapitalize="none" autoCorrect={false} autoComplete="off" secureTextEntry value={code} onChangeText={setCode} placeholder={t('Zaproszenie', 'Invitation')} />
    <Button label={busy ? t('Łączenie…', 'Pairing…') : t('Dołącz', 'Join')} disabled={busy || !code.trim()} onPress={join} solid />
  </Sheet>;
}

export function DevicesSheet({ book, mutate, close }: { book: Book; mutate: Mutate; close: () => void }) {
  const { c, t } = useUI();
  const [addresses, setAddresses] = useState<string[]>([]);
  const [address, setAddress] = useState('');
  const [invite, setInvite] = useState('');
  const [mode, setMode] = useState<'read' | 'write'>('read');
  const [busy, setBusy] = useState(false);
  const [info, setInfo] = useState('');
  const bookId = book.id;
  useEffect(() => {
    let live = true;
    if (!book.connected) {
      execute({ op: 'addresses' }).then((items: string[]) => {
        if (live) {
          setAddresses(items);
          setAddress(value => value || items[0] || '');
        }
      }).catch(() => { if (live) setAddresses([]); });
    }
    return () => { live = false; };
  }, [book.connected]);

  async function act(op: 'sync' | 'disconnect' | 'connect' | 'invite') {
    if (busy) return;
    setBusy(true);
    setInfo('');
    setInvite('');
    try {
      if (op === 'invite') {
        const result = await execute({ op, bookId, readOnly: mode === 'read' });
        setInvite(result.invite);
      } else {
        const result = await mutate(op === 'connect' ? { op, bookId, address: address.trim() } : { op, bookId });
        if (result && op === 'sync') setInfo(t('Połączenie odświeżone', 'Connection refreshed'));
      }
    } catch {
      setInfo(t('Zaproszenie może utworzyć urządzenie, które udostępniło notatnik. Sprawdź połączenie.', 'Only the inviting device can issue an invitation. Check your connection.'));
    } finally {
      setBusy(false);
    }
  }
  return <Sheet title={t('Urządzenia', 'Devices')} close={close}>
    <Txt style={styles.heading}>{book.name}</Txt>
    <Txt muted style={styles.small}>{t('Bezpośrednia, szyfrowana wymiana przez LAN lub Tailscale. Obie aplikacje muszą być otwarte. Zmiany są wymieniane okresowo.', 'Direct encrypted exchange over LAN or Tailscale. Keep both apps open. Changes sync periodically.')}</Txt>
    {book.connected ? <>
      <Txt style={{ fontSize: 15, color: c.accent }}>{book.address
        ? `${book.listening ? t('Nasłuch', 'Listening') : t('Wznów połączenie', 'Resume listening')} · ${book.address}`
        : book.readOnly ? t('Dołączono · tylko odczyt', 'Joined · read only') : t('Dołączono · z edycją', 'Joined · can edit')}</Txt>
      <Button icon="sync-outline" solid disabled={busy} label={busy ? t('Łączenie…', 'Connecting…') : t('Synchronizuj teraz', 'Sync now')} onPress={() => act('sync')} />
      {book.address && !book.readOnly && <Group title={t('Zaproszenie z tego urządzenia', 'Invitation from this device')}>
        <Segments<'read' | 'write'> value={mode} items={[['read', t('Tylko odczyt', 'Read only')], ['write', t('Z edycją', 'Can edit')]]}
          onChange={value => { if (!busy) { setMode(value); setInvite(''); } }} />
        <Txt muted style={styles.small}>{t('Każdy z kodem uzyska dostęp do notatnika, ale nie do hasła ukrytych notatek. Udostępniaj tylko zaufanym osobom.', 'Anyone with the code can access this notebook, but not the password for hidden notes. Only share with trusted people.')}</Txt>
        {invite ? <>
          <Txt selectable style={[styles.small, { backgroundColor: c.wash, padding: 12 }]}>{invite}</Txt>
          <Button icon="share-outline" label={t('Przekaż zaproszenie', 'Share invitation')}
            onPress={() => void Share.share({ message: invite }).catch(() => setInfo(t('Nie udostępniono. Spróbuj ponownie.', 'Sharing failed. Try again.')))} />
        </> : <Button icon="link-outline" label={t('Utwórz zaproszenie', 'Create invitation')} onPress={() => act('invite')} disabled={busy} />}
      </Group>}
      <Row label={t('Rozłącz', 'Disconnect')} icon="unlink-outline" disabled={busy} onPress={() => {
        Alert.alert(t('Rozłączyć notatnik?', 'Disconnect notebook?'), t('Dane zostaną na urządzeniu. Rozłączenie na urządzeniu zapraszającym unieważni zaproszenia.', 'Data stays on this device. Disconnecting the inviting device revokes invitations.'), [
          { text: t('Anuluj', 'Cancel'), style: 'cancel' },
          { text: t('Rozłącz', 'Disconnect'), style: 'destructive', onPress: () => act('disconnect') },
        ]);
      }} />
    </> : <Group title={t('Adres tego urządzenia', 'Address of this device')}>
      {addresses.map(item => <Row key={item} icon="wifi-outline" label={item} onPress={() => setAddress(item)}
        end={<Txt style={{ color: c.accent }}>{item === address ? '✓' : ''}</Txt>} />)}
      <Field autoCapitalize="none" autoCorrect={false} autoComplete="off" value={address} onChangeText={setAddress} placeholder="192.168.1.10:43797" />
      <Txt muted style={styles.small}>{t('Podaj prywatny adres IP i port 1024–65535. Na drugim urządzeniu wybierz „Dołącz z zaproszeniem”.', 'Enter a private IP and port 1024–65535. On the other device, choose “Join with invitation”.')}</Txt>
      <Button solid label={t('Udostępnij w sieci', 'Start sharing')} disabled={!isLocalAddress(address) || busy} onPress={() => act('connect')} />
    </Group>}
    {!!info && <Txt style={{ color: c.accent }}>{info}</Txt>}
  </Sheet>;
}
