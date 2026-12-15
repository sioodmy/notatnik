import { CameraView, useCameraPermissions } from 'expo-camera';
import * as SecureStore from 'expo-secure-store';
import { useEffect, useRef, useState } from 'react';
import { Alert, AppState, Image, Keyboard, Linking, Share, Switch, View } from 'react-native';
import { shareInvitationImage } from './files';
import { execute } from './native';
import { isLocalAddress, type Book, type Invitation, type Mutate, type Note } from './model';
import { Action, Button, Field, Group, Icon, Row, Segments, Sheet, Txt, styles, useUI } from './ui';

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

function isInvitation(code: string) {
  return code.length < 2048 && /^notatnik[12]\.\S+$/.test(code);
}

export function JoinSheet({ mutate, close, select }: { mutate: Mutate; close: () => void; select: (id: string) => void }) {
  const { c, t } = useUI();
  const [code, setCode] = useState('');
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [manual, setManual] = useState(false);
  const [scanned, setScanned] = useState(false);
  const [error, setError] = useState('');
  const [permission, requestPermission] = useCameraPermissions();
  const accepted = useRef(false);

  async function scan() {
    Keyboard.dismiss();
    setError('');
    try {
      const current = permission?.granted ? permission : await requestPermission();
      if (!current.granted) {
        setError(t('Zezwól na aparat w ustawieniach lub wklej kod tekstowy.', 'Allow camera access in Settings or paste the text code.'));
        return;
      }
      accepted.current = false;
      setScanning(true);
    } catch {
      setError(t('Nie można uruchomić aparatu. Wklej kod tekstowy.', 'Camera unavailable. Paste the text code.'));
    }
  }

  function accept(value: string) {
    if (accepted.current) return;
    if (!isInvitation(value.trim())) {
      setError(t('To nie jest kod zaproszenia Sputnika.', 'This QR code is not a Sputnik invitation.'));
      return;
    }
    accepted.current = true;
    setCode(value.trim());
    setScanned(true);
    setScanning(false);
    setError('');
  }

  async function join() {
    if (busy || !isInvitation(code.trim())) return;
    setBusy(true);
    try {
      const result = await mutate({ op: 'join', invite: code.trim(), name: name.trim() || t('Telefon lub tablet', 'Phone or tablet') });
      if (result?.createdId) select(result.createdId);
    } finally {
      setBusy(false);
    }
  }

  return <Sheet title={t('Dołącz do notatnika', 'Join notebook')} close={() => { if (!busy) close(); }}
    back={scanning ? () => { setScanning(false); setError(''); } : undefined}>
    {scanning ? <>
      <View style={{ overflow: 'hidden', borderRadius: 18, backgroundColor: '#111', height: 245 }}>
        <CameraView style={styles.grow} facing="back" barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
          onBarcodeScanned={({ data }) => accept(data)}
          onMountError={() => {
            setScanning(false);
            setError(t('Nie można uruchomić aparatu. Wklej kod tekstowy.', 'Camera unavailable. Paste the text code.'));
          }} />
        <View pointerEvents="none" style={{ position: 'absolute', alignSelf: 'center', top: 28, width: 188, height: 188,
          borderColor: '#fff', borderWidth: 2, borderRadius: 18 }} />
      </View>
      <Txt muted style={{ textAlign: 'center' }}>{t('Umieść kod QR w ramce.', 'Place the QR code inside the frame.')}</Txt>
    </> : <>
      <Txt muted>{t('Na urządzeniu udostępniającym wybierz „Pokaż kod QR”. Obie aplikacje muszą być otwarte w tej samej sieci lokalnej lub Tailscale.',
        'Choose “Show QR code” on the sharing device. Keep both apps open on the same local network or Tailscale.')}</Txt>
      {scanned
        ? <View style={[styles.row, { borderRadius: 14, padding: 12, backgroundColor: c.wash }]}>
            <Icon name="checkmark-circle-outline" color={c.accent} />
            <Txt style={styles.grow}>{t('Kod został odczytany', 'QR code scanned')}</Txt>
            <Action icon="close" label={t('Usuń kod', 'Clear code')} disabled={busy}
              onPress={() => { setScanned(false); setCode(''); }} />
          </View>
        : <Button icon="scan-outline" solid label={t('Skanuj QR', 'Scan QR')} onPress={scan} />}
      {!scanned && <Button quiet icon="key-outline" label={t('Wpisz lub wklej kod', 'Enter or paste a code')} onPress={() => setManual(!manual)} />}
      {manual && !scanned && <Field autoCapitalize="none" autoCorrect={false} autoComplete="off" secureTextEntry
        editable={!busy} value={code} onChangeText={setCode} placeholder={t('Kod zaproszenia', 'Invitation code')} />}
      {(manual || scanned) && <>
        <Field editable={!busy} maxLength={60} value={name} onChangeText={setName}
          placeholder={t('Nazwa urządzenia (opcjonalnie)', 'Device name (optional)')} />
        <Button solid label={busy ? t('Łączenie…', 'Pairing…') : t('Dołącz', 'Join')}
          disabled={busy || !isInvitation(code.trim())} onPress={join} />
      </>}
      {!!error && permission?.canAskAgain === false && !permission.granted && <Button quiet
        label={t('Otwórz ustawienia', 'Open Settings')} onPress={() => void Linking.openSettings()} />}
    </>}
    {!!error && <Txt accessibilityLiveRegion="polite" style={{ color: c.accent }}>{error}</Txt>}
  </Sheet>;
}

export function DevicesSheet({ book, mutate, close }: { book: Book; mutate: Mutate; close: () => void }) {
  const { c, t } = useUI();
  const [addresses, setAddresses] = useState<string[]>([]);
  const [address, setAddress] = useState('');
  const [network, setNetwork] = useState(false);
  const [invitation, setInvitation] = useState<Invitation>();
  const [mode, setMode] = useState<'read' | 'write'>('write');
  const [busy, setBusy] = useState(false);
  const [info, setInfo] = useState('');
  const [now, setNow] = useState(Date.now);
  const bookId = book.id;

  useEffect(() => {
    if (book.connected) return;
    let live = true;
    execute({ op: 'addresses' }).then((items: string[]) => {
      if (live) {
        setAddresses(items);
        setAddress(value => value || items[0] || '');
      }
    }).catch(() => { if (live) setNetwork(true); });
    return () => { live = false; };
  }, [book.connected]);

  useEffect(() => {
    if (!book.address) return;
    let reading = false;
    const timer = setInterval(async () => {
      setNow(Date.now());
      if (reading || AppState.currentState !== 'active') return;
      reading = true;
      try {
        await mutate({ op: 'snapshot', changesOnly: true }, true);
      } finally {
        reading = false;
      }
    }, 2000);
    return () => clearInterval(timer);
  }, [book.address, mutate]);

  const devices = (book.devices ?? []).filter(device => device.expiresAt === null || device.expiresAt > now);
  const code = invitation && invitation.expiresAt > now &&
    devices.some(device => device.id === invitation.id && device.expiresAt !== null) ? invitation : undefined;
  const access = (readOnly: boolean) => readOnly ? t('Tylko odczyt', 'Read only') : t('Z edycją', 'Can edit');

  async function issue() {
    if (busy) return;
    setBusy(true);
    setInfo('');
    try {
      const result = await mutate({ op: 'invite', bookId, readOnly: mode === 'read', address: book.connected ? undefined : address.trim() });
      setInvitation(result?.invitation);
    } finally {
      setBusy(false);
    }
  }

  async function act(command: { op: 'sync' | 'disconnect' } | { op: 'revokeDevice'; deviceId: string }) {
    if (busy) return;
    setBusy(true);
    setInfo('');
    try {
      const result = await mutate({ ...command, bookId });
      if (result && command.op === 'sync') setInfo(t('Synchronizacja zakończona.', 'Sync complete.'));
      if (result && command.op === 'disconnect') close();
    } finally {
      setBusy(false);
    }
  }

  async function share(kind: 'image' | 'text', value: string) {
    try {
      if (kind === 'image') await shareInvitationImage(value);
      else await Share.share({ message: value });
    } catch {
      setInfo(t('Nie udało się udostępnić kodu.', 'Could not share the code.'));
    }
  }

  return <Sheet title={t('Synchronizacja', 'Sync')} close={() => { if (!busy) close(); }}>
    <Txt style={styles.heading}>{book.name}</Txt>
    <Txt muted style={styles.small}>{t('Otwórz Sputnik na obu urządzeniach w tej samej sieci lokalnej lub Tailscale.',
      'Keep Sputnik open on both devices on the same local network or Tailscale.')}</Txt>
    {(!book.connected || !!book.address) && <>
      {code ? <View style={{ borderRadius: 18, backgroundColor: c.wash, padding: 14, gap: 8 }}>
        <Image source={{ uri: `data:image/png;base64,${code.qr}` }}
          accessibilityLabel={t('Kod QR zaproszenia', 'Invitation QR code')}
          resizeMode="contain" style={{ width: '100%', maxWidth: 236, aspectRatio: 1, alignSelf: 'center', borderRadius: 8 }} />
        <Txt style={{ textAlign: 'center', fontWeight: '600' }}>{t('Na drugim urządzeniu wybierz „Dołącz do notatnika”.', 'On the other device, choose “Join notebook”.')}</Txt>
        <Txt muted style={[styles.small, { textAlign: 'center' }]}>{t('Kod dla jednego urządzenia · ważny 10 minut', 'One device per code · valid for 10 minutes')}</Txt>
        <Button icon="share-outline" label={t('Udostępnij obraz QR', 'Share QR image')} onPress={() => share('image', code.qr)} />
        <Button quiet icon="key-outline" label={t('Udostępnij kod tekstowy', 'Share text code')} onPress={() => share('text', code.code)} />
      </View> : <View style={{ gap: 10, padding: 12, borderWidth: 1, borderColor: c.line, borderRadius: 18 }}>
        <Txt style={{ fontWeight: '600' }}>{t('Dodaj urządzenie', 'Add device')}</Txt>
        <Segments<'read' | 'write'> value={mode} items={[['write', access(false)], ['read', access(true)]]}
          onChange={value => { if (!busy) setMode(value); }} />
        {!book.connected && (network || !addresses.length ? <>
          <Txt muted style={styles.small}>{t('Adres tego urządzenia', 'This device’s address')}</Txt>
          {addresses.map(item => <Row key={item} icon="wifi-outline" label={item} onPress={() => setAddress(item)}
            end={<Txt style={{ color: c.accent }}>{item === address ? '✓' : ''}</Txt>} />)}
          <Field autoCapitalize="none" autoCorrect={false} autoComplete="off" value={address} onChangeText={setAddress} placeholder="192.168.1.10:43797" />
        </> : <Button quiet label={t('Zmień adres sieciowy', 'Change network address')} onPress={() => setNetwork(true)} />)}
        <Button solid icon="qr-code-outline" label={t('Pokaż kod QR', 'Show QR code')}
          disabled={busy || (!book.connected && !isLocalAddress(address))} onPress={issue} />
      </View>}
      {!!book.address && <Group title={t('Urządzenia', 'Devices')}>
        {!devices.length && <Txt muted>{t('Brak sparowanych urządzeń.', 'No paired devices yet.')}</Txt>}
        {devices.map(device => <View key={device.id} style={[styles.row, { backgroundColor: c.wash, borderRadius: 12, padding: 8, gap: 8 }]}>
          <Icon name={device.name ? 'hardware-chip-outline' : 'qr-code-outline'} color={c.dim} />
          <View style={styles.grow}>
            <Txt numberOfLines={1}>{device.name ?? t('Oczekuje na sparowanie', 'Waiting to pair')}</Txt>
            <Txt muted style={styles.small}>{access(device.readOnly)}</Txt>
          </View>
          <Action icon="close" color={c.accent} label={t('Usuń dostęp', 'Remove access')} disabled={busy}
            onPress={() => {
              const remove = () => act({ op: 'revokeDevice', deviceId: device.id });
              if (!device.name) void remove();
              else Alert.alert(t('Usunąć dostęp urządzenia?', 'Remove device access?'), device.name, [
                { text: t('Anuluj', 'Cancel'), style: 'cancel' },
                { text: t('Usuń dostęp', 'Remove access'), style: 'destructive', onPress: remove },
              ]);
            }} />
        </View>)}
      </Group>}
    </>}
    {book.connected && <>
      {!book.address && <Txt style={{ color: c.accent }}>{t('Dołączono', 'Joined')} · {access(book.readOnly)}</Txt>}
      <Button icon="sync-outline" disabled={busy}
        label={book.address && !book.listening ? t('Wznów udostępnianie', 'Resume sharing') : t('Synchronizuj teraz', 'Sync now')}
        onPress={() => act({ op: 'sync' })} />
      <Row label={book.address ? t('Wyłącz udostępnianie', 'Stop sharing') : t('Odłącz', 'Disconnect')}
        icon="unlink-outline" disabled={busy} onPress={() => {
          Alert.alert(t('Rozłączyć notatnik?', 'Disconnect notebook?'), book.address
            ? t('Wszystkie urządzenia utracą dostęp do synchronizacji.', 'All paired devices will lose sync access.')
            : t('Kopia notatnika zostanie na tym urządzeniu.', 'This device keeps a copy of the notebook.'), [
            { text: t('Anuluj', 'Cancel'), style: 'cancel' },
            { text: t('Rozłącz', 'Disconnect'), style: 'destructive', onPress: () => act({ op: 'disconnect' }) },
          ]);
        }} />
    </>}
    {!!info && <Txt accessibilityLiveRegion="polite" style={{ color: c.accent }}>{info}</Txt>}
  </Sheet>;
}
