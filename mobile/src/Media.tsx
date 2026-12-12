import { randomUUID } from 'expo-crypto';
import { File } from 'expo-file-system';
import { launchImageLibraryAsync } from 'expo-image-picker';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, AppState, Image, PanResponder, Pressable, ScrollView, StyleSheet, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Voice } from './Audio';
import { removeCached } from './files';
import { mediaBytes, type Attachment, type Media, type Note } from './model';
import { execute } from './native';
import { Action, Button, Field, Icon, Reveal, Sheet, Txt, styles, useBack, useUI } from './ui';

const source = (file: Attachment) => ({ uri: `data:${file.mime};base64,${file.data}` });
export type ShowStory = (album: Media, index: number) => void;

export function MediaBlock({ block, compact, showStory, note }: {
  block: Media; compact?: boolean; showStory: ShowStory; note?: Note;
}) {
  const { t, c, sleepDays } = useUI();
  const [last, setLast] = useState(0);
  const activeAt = Math.max(last, note?.lastMediaUse ?? 0, note?.modified ?? Date.now());
  const sleeping = !!sleepDays && Date.now() - activeAt >= sleepDays * 86400000;
  function wake() {
    const now = Date.now();
    setLast(now);
    if (note?.id) void execute({ op: 'touchMedia', mediaId: block.id, noteId: note.id }).catch(() => {});
  }
  if (!block.files.length) return null;
  const cover = block.files[0];
  const title = block.title || t('Album', 'Album');
  const photos = block.files.length;
  if (block.kind === 'audio') return <View style={{ opacity: sleeping ? 0.62 : 1 }}>
    <Voice title={block.title} file={cover} peaks={block.peaks} wake={wake} />
  </View>;
  const open = (index: number) => { wake(); showStory(block, index); };
  if (compact) return <Pressable onPress={() => open(0)} accessibilityRole="button" style={[styles.row, { backgroundColor: c.wash, padding: 8, borderRadius: 16 }]}>
    <Image source={source(cover)} blurRadius={sleeping ? 7 : 0} style={{ width: 58, height: 58, borderRadius: 11 }} />
    <View style={styles.grow}>
      <Txt numberOfLines={1} style={{ fontWeight: '600' }}>{title}</Txt>
      <Txt muted style={styles.small}>{t('Zdjęcia', 'Photos')} · {photos}</Txt>
    </View>
    <Icon name="images-outline" color={c.dim} />
  </Pressable>;
  return <View style={{ gap: 8 }}>
    <Txt style={{ fontWeight: '600' }}>{title}  ·  {photos}</Txt>
    <View style={[styles.row, { gap: 5 }]}>
      {block.files.slice(0, 3).map((file, i) => <Pressable key={i} style={{ flex: 1 }} onPress={() => open(i)}
        accessibilityRole="button" accessibilityLabel={`${title} ${i + 1}`}>
        <Image source={source(file)} blurRadius={sleeping ? 7 : 0} style={{ width: '100%', height: 128, borderRadius: 12 }} />
        {i === 2 && photos > 3 && <View style={[StyleSheet.absoluteFill, styles.center, { backgroundColor: '#0005', borderRadius: 12 }]}>
          <Txt style={[styles.heading, { color: '#fff' }]}>+{photos - 3}</Txt>
        </View>}
      </Pressable>)}
    </View>
  </View>;
}

export function Story({ album, start, close }: { album: Media; start: number; close: () => void }) {
  const { reduced, t } = useUI();
  const { top, bottom } = useSafeAreaInsets();
  const [index, setIndex] = useState(start);
  const [loaded, setLoaded] = useState(-1);
  const [failed, setFailed] = useState(-1);
  const [paused, pause] = useState(reduced);
  const [held, hold] = useState(false);
  const [active, setActive] = useState(AppState.currentState === 'active');
  const [progress, setProgress] = useState(0);
  const elapsed = useRef(0);
  const length = album.files.length;
  useBack(close);
  const move = (delta: number) => {
    elapsed.current = 0;
    setProgress(0);
    setIndex(i => Math.max(0, Math.min(length - 1, i + delta)));
  };
  useEffect(() => {
    const sub = AppState.addEventListener('change', state => setActive(state === 'active'));
    return () => sub.remove();
  }, []);
  useEffect(() => {
    if (!active || paused || held || loaded !== index) return;
    let last = Date.now();
    const timer = setInterval(() => {
      const now = Date.now();
      elapsed.current += now - last;
      last = now;
      setProgress(Math.min(1, elapsed.current / 5000));
      if (elapsed.current >= 5000) {
        if (index < length - 1) move(1);
        else pause(true);
      }
    }, 50);
    return () => clearInterval(timer);
  }, [active, paused, held, index, length, loaded]);
  const width = useRef(1);
  const down = useRef(0);
  const pan = useRef(PanResponder.create({
    onStartShouldSetPanResponder: () => true,
    onPanResponderGrant: () => { hold(true); down.current = Date.now(); },
    onPanResponderRelease: (e, gesture) => {
      hold(false);
      if (gesture.dy > 82 && gesture.dy > Math.abs(gesture.dx)) close();
      else if (Math.abs(gesture.dx) > 44) move(gesture.dx > 0 ? -1 : 1);
      else if (Date.now() - down.current < 300) move(e.nativeEvent.locationX < width.current * 0.4 ? -1 : 1);
    },
    onPanResponderTerminate: () => hold(false),
  })).current;
  const photo = useMemo(() => source(album.files[index]), [album.files, index]);
  return <Reveal style={{ ...StyleSheet.absoluteFillObject, backgroundColor: '#101013', paddingTop: top + 12, paddingBottom: bottom + 10 }}>
    <Image blurRadius={36} style={[StyleSheet.absoluteFill, { opacity: 0.36 }]} source={photo} />
    <View style={[styles.row, { paddingHorizontal: 16, gap: 3 }]}>
      {album.files.map((_, i) => <View key={i} style={{ flex: 1, height: 3, borderRadius: 2, backgroundColor: '#fff5' }}>
        <View style={{ height: 3, borderRadius: 2, backgroundColor: '#fff', width: `${i < index ? 100 : i === index ? 100 * progress : 0}%` }} />
      </View>)}
    </View>
    <View style={[styles.row, { paddingHorizontal: 14, marginTop: 10 }]}>
      <Txt numberOfLines={1} style={{ color: '#fff', fontWeight: '600', flex: 1 }}>{album.title}</Txt>
      <Action icon={paused ? 'play' : 'pause'} label={paused ? t('Wznów', 'Resume') : t('Pauza', 'Pause')} color="#fff" onPress={() => {
        if (paused && progress >= 1) move(-index);
        pause(!paused);
      }} />
      <Action icon="close" label={t('Zamknij', 'Close')} color="#fff" onPress={close} />
    </View>
    <View style={styles.grow} {...pan.panHandlers} onLayout={e => { width.current = e.nativeEvent.layout.width; }}>
      <Reveal key={index} style={{ flex: 1, pointerEvents: 'none' }}>
        <Image source={photo} onLoad={() => setLoaded(index)} onError={() => setFailed(index)}
          resizeMode="contain" style={{ width: '100%', height: '100%' }} />
        {loaded !== index && <View style={[StyleSheet.absoluteFill, styles.center]}>
          {failed === index ? <Txt style={{ color: '#fff' }}>{t('Nie można odczytać tego zdjęcia', 'Could not open this photo')}</Txt>
            : <ActivityIndicator color="#fff" />}
        </View>}
      </Reveal>
    </View>
    <View style={[styles.row, styles.center, { gap: 20 }]}>
      <Action icon="chevron-back" disabled={!index} color="#fff" label={t('Poprzednie', 'Previous')} onPress={() => move(-1)} />
      <Txt style={{ color: '#fff', fontVariant: ['tabular-nums'] }}>{index + 1} / {length}</Txt>
      <Action icon="chevron-forward" disabled={index === length - 1} color="#fff" label={t('Następne', 'Next')} onPress={() => move(1)} />
    </View>
  </Reveal>;
}

export function AlbumSheet({ album, apply, close, limit }: { album?: Media; apply: (block: Media) => void; close: () => void; limit: number }) {
  const { t, c } = useUI();
  const [title, setTitle] = useState(album?.title ?? '');
  const [files, setFiles] = useState<Attachment[]>(album?.files ?? []);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const block: Media = { id: album?.id ?? '', kind: 'album', files, title };
  async function pick() {
    setBusy(true);
    setError('');
    const cached: string[] = [];
    try {
      const result = await launchImageLibraryAsync({
        mediaTypes: ['images'], allowsMultipleSelection: true, orderedSelection: true, selectionLimit: Math.min(20, 100 - files.length), quality: 0.85,
      });
      if (result.canceled) return;
      cached.push(...result.assets.map(asset => asset.uri));
      if (result.assets.length + files.length > 100) throw new Error('size');
      let bytes = mediaBytes([block]);
      const additions: Attachment[] = [];
      for (const asset of result.assets) {
        const file = new File(asset.uri);
        bytes += file.size;
        if (bytes > limit || !file.size) throw new Error('size');
        const data = await file.base64();
        const mime = data.startsWith('/9j/') ? 'image/jpeg' : data.startsWith('iVBOR') ? 'image/png' : asset.mimeType;
        if (!mime || !/^image\/(jpeg|jpg|png|webp|heic|heif|gif)$/.test(mime)) throw new Error('format');
        additions.push({ data, mime });
      }
      setFiles([...files, ...additions]);
    } catch {
      setError(t('Nie dodano zdjęć. Sprawdź format, dostęp i limit 24 MiB na notatnik.', 'No photos added. Check format, permission and the 24 MiB notebook limit.'));
    } finally {
      cached.forEach(removeCached);
      setBusy(false);
    }
  }
  return <Sheet title={album ? t('Edytuj album', 'Edit album') : t('Nowy album', 'New album')} close={close}>
    <Field value={title} onChangeText={setTitle} placeholder={t('Nazwa albumu', 'Album title')} />
    <ScrollView horizontal contentContainerStyle={{ gap: 8 }}>
      {files.map((file, i) => <View key={i}>
        <Image source={source(file)} style={{ width: 108, height: 145, borderRadius: 12 }} />
        <Action icon="close-circle" color="white" label={t('Usuń zdjęcie', 'Remove photo')} disabled={busy}
          style={{ position: 'absolute', right: 1, top: 1, backgroundColor: '#1116' }}
          onPress={() => setFiles(files.filter((_, n) => n !== i))} />
      </View>)}
    </ScrollView>
    <Button icon="images-outline" disabled={busy || files.length >= 100} label={busy ? t('Wczytywanie…', 'Loading…') : t('Wybierz zdjęcia', 'Choose photos')} onPress={pick} />
    {!!error && <Txt style={{ color: c.accent }}>{error}</Txt>}
    <Button label={t('Zapisz album', 'Save album')} solid disabled={busy || !files.length}
      onPress={() => apply({ ...block, id: album?.id ?? randomUUID(), title: title.trim() || 'Album' })} />
  </Sheet>;
}
