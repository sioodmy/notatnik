import { BoardPreview } from './Kanban';
import { readBoard } from './kanbanData';
import { NoteTable } from './NoteTable';
import { Flashcards } from './Flashcards';
import { readStash } from './stashData';
import { readRoutine } from './routineData';
import { RoutineCard } from './RoutineWidget';
import { today } from './dates';
import { randomUUID } from 'expo-crypto';
import { ImageManipulator, SaveFormat } from 'expo-image-manipulator';
import { File } from 'expo-file-system';
import { launchImageLibraryAsync } from 'expo-image-picker';
import { memo, useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, Animated, AppState, VirtualizedList, Image, PanResponder, Pressable, ScrollView, StyleSheet, useWindowDimensions, View, type ImageProps } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { TranscriptBlock, Voice } from './Audio';
import { removeCached } from './files';
import { mediaBytes, type Attachment, type AudioPolicy, type Media, type Note } from './model';
import { execute } from './native';
import { polishCountForm } from './text';
import { Action, Button, Field, Icon, Reveal, Row, Sheet, Txt, styles, useBack, useUI } from './ui';

const previewSource = (file: Attachment) => file.preview ? {uri: `data:image/jpeg;base64,${file.preview}`} : source(file);
const source = (file: Attachment) => ({ uri: `data:${file.mime};base64,${file.data}` });
export type ShowStory = (album: Media, index: number) => void;

const AlbumThumbnail = memo(function AlbumThumbnail({ file, sleeping, usePreview = true, style, fit }: {
  file: Attachment; sleeping?: boolean; usePreview?: boolean; style: ImageProps['style']; fit?: ImageProps['resizeMode'];
}) {
  const [failedPreview, setFailedPreview] = useState<string>();
  const hasPreview = usePreview && !!file.preview && failedPreview !== file.preview;
  const image = useMemo(() => hasPreview ? previewSource(file) : source(file), [file, hasPreview]);
  return <Image resizeMode={fit} resizeMethod="resize" fadeDuration={0} source={image} blurRadius={sleeping ? 3 : 0}
    onError={hasPreview ? () => setFailedPreview(file.preview) : undefined} style={style} />;
});

export function MediaBlock({ block, compact, showStory, note, writable, onConvertAudioToText, onSetAudioPolicy, onBoard }: {
  block: Media;
  compact?: boolean;
  showStory: ShowStory;
  note?: Note;
  writable?: boolean;
  onBoard?: () => void;
  onConvertAudioToText?: (plain?: boolean) => void;
  onSetAudioPolicy?: (policy: AudioPolicy | null) => void;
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
  if (block.kind === 'transcript') {
    return <TranscriptBlock block={block} compact={compact} />;
  }
  if (block.kind === 'kanban') return <BoardPreview board={readBoard(block)} compact={compact} open={onBoard ?? (() => {})} />;
  if (block.kind === 'flashcards') return <Flashcards media={block} compact={compact} open={onBoard} />;
  if (block.kind === 'stash') return onBoard ? <Row icon="file-tray-outline" label={block.title || 'Stash'}
    detail={String(readStash(block).items.filter(item => !item.archived).length)} onPress={onBoard} /> : <Txt>{block.title || 'Stash'}</Txt>;
  if (block.kind === 'form') return onBoard ? <Row icon="clipboard-outline" label={block.title}
    detail={t('Formularz', 'Form')} onPress={onBoard} /> : <Txt>{block.title}</Txt>;
  if (block.kind === 'table') return <NoteTable media={block} compact open={onBoard} />;
  if (block.kind === 'routine') {
    const routine = readRoutine(block);
    return routine ? <Pressable onPress={onBoard} accessibilityRole="button">
      <RoutineCard routine={routine} day={today()} compact />
    </Pressable> : null;
  }
  if (!block.files.length) return null;
  const cover = block.files[0];
  const title = block.title || t('Album', 'Album');
  const photos = block.files.length;
  if (block.kind === 'sheet') return <Pressable onPress={() => {wake(); showStory(block, 0);}}
    accessibilityRole="button" style={[styles.row, {padding: 8, gap: 12, borderRadius: 12, backgroundColor: c.wash}]}>
    <Image source={source(block.files[1])} resizeMode="cover" style={{width: 65, height: 75, borderRadius: 5}} />
    <View style={styles.grow}><Txt numberOfLines={1}>{block.title}</Txt><Txt muted>{t('Podgląd kartki', 'Sheet preview')}</Txt></View>
    <Icon name="chevron-forward" color={c.dim} />
  </Pressable>;
  if (block.kind === 'pdf') {
    const pages = Math.max(1, block.pages ?? 1);
    const bytes = mediaBytes([block]);
    const sizeLabel = bytes >= 1024 * 1024 ? `${(bytes / (1024 * 1024)).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
    return <Pressable onPress={() => { wake(); showStory(block, 0); }}
      accessibilityRole="button" style={[styles.row, { padding: 10, gap: 12, borderRadius: 14, backgroundColor: c.wash, opacity: sleeping ? 0.62 : 1 }]}>
      {cover.preview ? (
        <Image source={{ uri: `data:image/jpeg;base64,${cover.preview}` }} resizeMode="cover"
          style={{ width: 48, height: 64, borderRadius: 6, backgroundColor: '#fff' }} />
      ) : (
        <View style={[styles.center, { width: 48, height: 64, borderRadius: 6, backgroundColor: c.paper, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line }]}>
          <Icon name="document-text-outline" size={22} color={c.accent} />
        </View>
      )}
      <View style={styles.grow}>
        <Txt numberOfLines={1} style={{ fontWeight: '600' }}>{block.title || t('Dokument PDF', 'PDF document')}</Txt>
        <Txt muted style={styles.small}>
          PDF · {pages} {pages === 1 ? t('strona', 'page') : t('str.', 'pages')} · {sizeLabel}
        </Txt>
      </View>
      <Icon name="chevron-forward" color={c.dim} />
    </Pressable>;
  }
  if (block.kind === 'audio') return <View style={{ opacity: sleeping ? 0.62 : 1 }}>
    <Voice
      title={block.title}
      file={cover}
      peaks={block.peaks}
      transcript={block.transcript}
      noteId={note?.media.some(item => item.id === block.id) ? note.id : undefined}
      media={block}
      noteModified={note?.modified}
      writable={writable}
      wake={wake}
      onConvertAudioToText={onConvertAudioToText}
      onSetAudioPolicy={onSetAudioPolicy}
    />
  </View>;
  const open = (index: number) => { wake(); showStory(block, index); };
  if (block.kind === 'image' || (block.kind === 'album' && photos === 1)) {
    return <Pressable onPress={() => open(0)} accessibilityRole="button"
      accessibilityLabel={block.title || t('Otwórz obraz', 'Open image')}>
      <AlbumThumbnail file={cover} sleeping={sleeping} usePreview={sleeping}
        style={{ width: '100%', height: compact ? 100 : 240 }} fit="contain" />
    </Pressable>;
  }
  const photoCount = t(`${photos} ${polishCountForm(photos, 'zdjęcie', 'zdjęcia', 'zdjęć')}`,
    `${photos} ${photos === 1 ? 'photo' : 'photos'}`);
  const caption = <View style={{ paddingHorizontal: 15, paddingVertical: 10, gap: 4, flexShrink: 1 }}>
    <Txt numberOfLines={2} style={{ fontSize: 15, fontWeight: '600', letterSpacing: -0.37 }}>{title}</Txt>
    <View style={[styles.row, { gap: 5 }]}>
      <Icon name="image-outline" size={13} color={c.dim} />
      <Txt muted style={{ fontSize: 12 }}>{photoCount}</Txt>
      {compact && <Icon name="chevron-forward" size={11} color={c.dim} />}
    </View>
  </View>;
  if (compact) return <Pressable onPress={() => open(0)} accessibilityRole="button"
    style={[styles.row, { gap: 0, backgroundColor: c.wash, borderRadius: 17, minHeight: 76, overflow: 'hidden' }]}>
    <AlbumThumbnail file={cover} sleeping={sleeping} style={{ width: 106, height: 76, alignSelf: 'stretch' }} />
    {caption}
  </Pressable>;
  return <View style={{ backgroundColor: c.wash, borderRadius: 17, overflow: 'hidden' }}>
    <View style={[styles.row, { gap: 3 }]}>
      {block.files.slice(0, 3).map((file, i) => <Pressable key={i} style={{ flex: 1 }} onPress={() => open(i)}
        accessibilityRole="button" accessibilityLabel={`${title} ${i + 1}`}>
        <AlbumThumbnail file={file} sleeping={sleeping} usePreview={sleeping || file.mime !== 'image/png'}
          style={{ width: '100%', height: 156 }} />
        {i === 2 && photos > 3 && <View style={[StyleSheet.absoluteFill, styles.center, { backgroundColor: '#0005' }]}>
          <Txt style={[styles.heading, { color: '#fff' }]}>+{photos - 3}</Txt>
        </View>}
      </Pressable>)}
    </View>
    {caption}
  </View>;
}

export function SheetPreview({sheet, close}: {sheet: Media; close: () => void}) {
  const {c, t} = useUI();
  const {top, bottom} = useSafeAreaInsets();
  const {width} = useWindowDimensions();
  const [zoom, setZoom] = useState(false);
  const position = useRef(0);
  const pageWidth = zoom ? width * 2 : width;
  const height = pageWidth * 1123 / 794;
  const pages = useMemo(() => new Map(sheet.files.slice(1).map((file, i) => [file.page ?? i, file])), [sheet.files]);
  const count = (sheet.files[sheet.files.length - 1]?.page ?? sheet.files.length - 2) + 1;
  useBack(close);
  const list = <VirtualizedList<Attachment | undefined> key={pageWidth} data={pages} style={{width: pageWidth}}
      initialScrollIndex={Math.min(count-1, Math.floor(position.current))}
      onScroll={event => { position.current = Math.max(0,event.nativeEvent.contentOffset.y / height); }} scrollEventThrottle={64}
      getItem={(data: Map<number, Attachment>, index: number) => data.get(index)}
      getItemCount={() => count} keyExtractor={(_, i) => String(i)} initialNumToRender={2}
      getItemLayout={(_, i) => ({length: height, offset: height*i, index: i})}
      renderItem={({item, index}) => item ? <Image accessible accessibilityLabel={t('Strona', 'Page')+' '+(index+1)}
        resizeMethod="resize" source={source(item)} style={{width: pageWidth, height}} /> :
        <View style={{width: pageWidth, height, backgroundColor: '#fffefa'}} />} />;
  return <View style={[StyleSheet.absoluteFill, {backgroundColor: c.paper, paddingTop: top, paddingBottom: bottom}]}>
    <View style={[styles.row, {padding: 12}]}>
      <Txt numberOfLines={1} style={[styles.heading, styles.grow]}>{sheet.title}</Txt>
      <Action icon={zoom ? 'contract-outline' : 'expand-outline'}
        label={zoom ? t('Dopasuj szerokość', 'Fit to width') : t('Powiększ kartkę', 'Zoom sheet')} onPress={() => setZoom(value => !value)} />
      <Action icon="close" label={t('Zamknij', 'Close')} onPress={close} />
    </View>
    <ScrollView horizontal scrollEnabled={zoom} style={{flex: 1}} contentContainerStyle={{alignItems: 'stretch'}}>
      {list}
    </ScrollView>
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
  const progress = useRef(new Animated.Value(0)).current;
  const segment = useRef(0);
  const elapsed = useRef(0);
  const length = album.files.length;
  useBack(close);
  const move = (delta: number) => {
    elapsed.current = 0;
    segment.current++;
    progress.setValue(0);
    setIndex(i => Math.max(0, Math.min(length - 1, i + delta)));
  };
  useEffect(() => {
    const sub = AppState.addEventListener('change', state => setActive(state === 'active'));
    return () => sub.remove();
  }, []);
  useEffect(() => {
    if (!active || paused || held || loaded !== index) return;
    const start = Date.now();
    const previous = elapsed.current;
    const generation = segment.current;
    const animation = Animated.timing(progress, {
      toValue: 1, duration: Math.max(0, 5000-previous), useNativeDriver: true,
      isInteraction: false, easing: value => value,
    });
    animation.start(({finished}) => {
      if (!finished || segment.current !== generation) return;
      elapsed.current = 5000;
      if (index < length-1) move(1);
      else pause(true);
    });
    return () => {
      animation.stop();
      if (segment.current === generation) elapsed.current = Math.min(5000,previous+Date.now()-start);
    };
  }, [active, paused, held, index, length, loaded, progress]);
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
    {album.files[index].preview && <Image blurRadius={12} style={[StyleSheet.absoluteFill, { opacity: 0.36 }]} source={previewSource(album.files[index])} />}
    <View style={[styles.row, { paddingHorizontal: 16, gap: 3 }]}>
      {album.files.map((_, i) => <View key={i} style={{ flex: 1, height: 3, borderRadius: 2, backgroundColor: '#fff5' }}>
        <Animated.View style={{ height: 3, borderRadius: 2, backgroundColor: '#fff', transformOrigin:'left',
          transform:[{scaleX:i < index ? 1 : i === index ? progress : 0}] }} />
      </View>)}
    </View>
    <View style={[styles.row, { paddingHorizontal: 14, marginTop: 10 }]}>
      <Txt numberOfLines={1} style={{ color: '#fff', fontWeight: '600', flex: 1 }}>{album.title}</Txt>
      <Action icon={paused ? 'play' : 'pause'} label={paused ? t('Wznów', 'Resume') : t('Pauza', 'Pause')} color="#fff" onPress={() => {
        if (paused && elapsed.current >= 5000) move(-index);
        pause(!paused);
      }} />
      <Action icon="close" label={t('Zamknij', 'Close')} color="#fff" onPress={close} />
    </View>
    <View style={styles.grow} {...pan.panHandlers} onLayout={e => { width.current = e.nativeEvent.layout.width; }}>
      <View key={index} style={{ flex: 1, pointerEvents: 'none' }}>
        <Image source={photo} onLoad={() => setLoaded(index)} onError={() => setFailed(index)}
          fadeDuration={0} resizeMode="contain" style={{ width: '100%', height: '100%' }} />
        {loaded !== index && <View style={[StyleSheet.absoluteFill, styles.center]}>
          {failed === index ? <Txt style={{ color: '#fff' }}>{t('Nie można odczytać tego zdjęcia', 'Could not open this photo')}</Txt>
            : <ActivityIndicator color="#fff" />}
        </View>}
      </View>
    </View>
    <View style={[styles.row, styles.center, { gap: 20 }]}>
      <Action icon="chevron-back" disabled={!index} color="#fff" label={t('Poprzednie', 'Previous')} onPress={() => move(-1)} />
      <Txt style={{ color: '#fff', fontVariant: ['tabular-nums'] }}>{index + 1} / {length}</Txt>
      <Action icon="chevron-forward" disabled={index === length - 1} color="#fff" label={t('Następne', 'Next')} onPress={() => move(1)} />
    </View>
  </Reveal>;
}

async function previewPhoto(uri: string, width: number, height: number, edge: number) {
  const context = ImageManipulator.manipulate(uri);
  try {
    context.resize(width >= height ? {width:edge} : {height:edge});
    const image = await context.renderAsync();
    try {
      const result = await image.saveAsync({format:SaveFormat.JPEG, compress:0.68, base64:true});
      removeCached(result.uri);
      if (result.base64 && result.base64.length <= 32768) return result.base64;
    } finally { image.release(); }
  } finally { context.release(); }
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
        mediaTypes: ['images'], allowsMultipleSelection: true, orderedSelection: true, selectionLimit: Math.min(20, 100 - files.length), quality: 1,
      });
      if (result.canceled) return;
      cached.push(...result.assets.map(asset => asset.uri));
      if (result.assets.length + files.length > 100) throw new Error('size');
      let bytes = mediaBytes([block]);
      const additions: Attachment[] = [];
      for (const asset of result.assets) {
        let file = new File(asset.uri);
        let mime = asset.mimeType?.toLowerCase();
        if (!mime) {
          const ext = (asset.fileName ?? asset.uri).split('.').pop()?.toLowerCase();
          if (ext && ['png','gif','webp','jpeg','jpg'].includes(ext)) mime = `image/${ext}`;
        }
        if (!file.size || file.size > 64*1024*1024) throw new Error('size');
        if (mime !== 'image/gif' && mime !== 'image/webp' && (Math.max(asset.width,asset.height)>2048 || mime !== 'image/png')) {
          if (asset.width*asset.height > 40_000_000) throw new Error('size');
          const context = ImageManipulator.manipulate(asset.uri);
          try {
            if (Math.max(asset.width,asset.height)>2048) context.resize(asset.width>=asset.height ? {width:2048} : {height:2048});
            const rendered = await context.renderAsync();
            try {
              const png = mime === 'image/png';
              const photo = await rendered.saveAsync({format:png ? SaveFormat.PNG : SaveFormat.JPEG, compress:0.82});
              cached.push(photo.uri);
              const optimized = new File(photo.uri);
              if (Math.max(asset.width,asset.height)>2048 || optimized.size<file.size || !['image/png','image/jpeg'].includes(mime ?? '')) {
                file = optimized;
                mime = png ? 'image/png' : 'image/jpeg';
              }
            } finally { rendered.release(); }
          } finally { context.release(); }
        }
        bytes += file.size;
        if (bytes > limit) throw new Error('size');
        const data = await file.base64();
        mime = data.startsWith('/9j/') ? 'image/jpeg' : data.startsWith('iVBOR') ? 'image/png' : mime;
        if (!mime || !/^image\/(jpeg|jpg|png|webp|heic|heif|gif)$/.test(mime)) throw new Error('format');
        let preview: string | undefined;
        if (files.length + additions.length < 3 && file.size > 32768 && asset.width*asset.height <= 40_000_000) {
          preview = await previewPhoto(file.uri, asset.width, asset.height, 320).catch(() => undefined)
            ?? await previewPhoto(file.uri, asset.width, asset.height, 160).catch(() => undefined);
          if (preview && bytes + preview.length*0.75 <= limit) bytes += preview.length*0.75;
          else preview = undefined;
        }
        additions.push({ data, mime, preview });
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
        <AlbumThumbnail file={file} style={{ width: 108, height: 145, borderRadius: 12 }} />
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
