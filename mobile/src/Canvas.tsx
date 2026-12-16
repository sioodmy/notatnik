import { Buffer } from 'buffer';
import { randomUUID } from 'expo-crypto';
import { encode } from 'jpeg-js';
import { memo, useEffect, useMemo, useRef, useState } from 'react';
import { Alert, StyleSheet, View, type GestureResponderEvent } from 'react-native';
import Svg, { Circle, Path } from 'react-native-svg';
import type { Media } from './model';
import { Action, Button, Icon, Layer, Txt, styles, useBack, useUI } from './ui';

type Point = [number, number];
type Stroke = { id: string; type: 'freedraw'; points: Point[]; x: number; y: number; strokeColor: string; strokeWidth: number };
type Scene = { version: 1; paper: string; elements: Stroke[]; files: Record<string, unknown> };

globalThis.Buffer ??= Buffer;

const width = 794;
const height = 1123;
const ink = '#262423';
const maxPoints = 4200;

export function editableScene(media?: Media): Scene | undefined {
  if (!media) return { version: 1, paper: 'blank', elements: [], files: {} };
  try {
    const scene = JSON.parse(Buffer.from(media.files[0]?.data ?? '', 'base64').toString('utf8'));
    if (scene.version !== 1 || media.files.length !== 2 || !Array.isArray(scene.elements) ||
        scene.paper !== 'blank' || scene.markers?.length || Object.keys(scene.files ?? {}).length ||
        !scene.elements.every((item: Stroke & { angle?: number; isDeleted?: boolean; customData?: unknown }) =>
          item.type === 'freedraw' && !item.angle && !item.isDeleted && !item.customData && Array.isArray(item.points) && item.points.length > 0 &&
          item.points.every(([x, y]) => Number.isFinite(x) && Number.isFinite(y) &&
            x + item.x >= 0 && x + item.x <= width && y + item.y >= 0 && y + item.y <= height) &&
          Number.isFinite(item.strokeWidth) && item.strokeWidth > 0 && item.strokeWidth < 12)) return;
    if (scene.elements.reduce((total: number, item: Stroke) => total + item.points.length, 0) > maxPoints) return;
    return scene as Scene;
  } catch {
    return undefined;
  }
}

function strokeSegments(stroke: Stroke, draw: (a: Point, b: Point, size: number, color: string) => void) {
  let prev: Point | undefined;
  for (const [x, y] of stroke.points) {
    const next: Point = [x + stroke.x, y + stroke.y];
    draw(prev ?? next, next, stroke.strokeWidth, stroke.strokeColor);
    prev = next;
  }
}

function preview(scene: Scene) {
  const scale = 0.6;
  const w = Math.round(width * scale);
  const h = Math.round(height * scale);
  const pixels = Buffer.alloc(w * h * 4, 255);
  for (const stroke of scene.elements) strokeSegments(stroke, (a, b, size, color) => {
    const radius = Math.max(1, Math.round(size * scale / 2));
    const length = Math.max(1, Math.ceil(Math.hypot((b[0] - a[0]) * scale, (b[1] - a[1]) * scale)));
    const hex = /^#[\da-f]{6}$/i.test(color) ? color : ink;
    const rgb = [1, 3, 5].map(i => Number.parseInt(hex.slice(i, i + 2), 16));
    for (let step = 0; step <= length; step++) {
      const t = step / length;
      const x = Math.round((a[0] + (b[0] - a[0]) * t) * scale);
      const y = Math.round((a[1] + (b[1] - a[1]) * t) * scale);
      for (let dy = -radius; dy <= radius; dy++) for (let dx = -radius; dx <= radius; dx++) {
        if (dx * dx + dy * dy > radius * radius || x + dx < 0 || y + dy < 0 || x + dx >= w || y + dy >= h) continue;
        const offset = ((y + dy) * w + x + dx) * 4;
        pixels[offset] = rgb[0];
        pixels[offset + 1] = rgb[1];
        pixels[offset + 2] = rgb[2];
      }
    }
  });
  return Buffer.from(encode({ data: pixels, width: w, height: h }, 78).data).toString('base64');
}

const Ink = memo(function Ink({ stroke, scale }: { stroke: Stroke; scale: number }) {
  const thickness = Math.max(1 / scale, stroke.strokeWidth);
  const [first, ...rest] = stroke.points;
  if (!rest.length) {
    return <Circle cx={stroke.x + first[0]} cy={stroke.y + first[1]} r={thickness / 2} fill={stroke.strokeColor} />;
  }
  const path = `M${stroke.x + first[0]} ${stroke.y + first[1]}` +
    rest.map(([x, y]) => `L${stroke.x + x} ${stroke.y + y}`).join('');
  return <Path d={path} fill="none" stroke={stroke.strokeColor} strokeWidth={thickness}
    strokeLinecap="round" strokeLinejoin="round" />;
});

const InkLayer = memo(function InkLayer({ strokes, scale }: { strokes: Stroke[]; scale: number }) {
  return <Svg width="100%" height="100%" viewBox={`0 0 ${width} ${height}`} style={StyleSheet.absoluteFill}>
    {strokes.map(stroke => <Ink key={stroke.id} stroke={stroke} scale={scale} />)}
  </Svg>;
});

export function Canvas({ media, scene, close, save }: {
  media?: Media; scene: Scene; close: () => void; save: (media: Media) => boolean;
}) {
  const { c, t } = useUI();
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [strokes, setStrokes] = useState(scene.elements);
  const [drawing, setDrawing] = useState<Stroke>();
  const current = useRef<Stroke | undefined>(undefined);
  const frame = useRef<number | undefined>(undefined);
  useEffect(() => () => {
    if (frame.current !== undefined) cancelAnimationFrame(frame.current);
  }, []);
  const scale = Math.min(Math.max(0, size.width - 24) / width, Math.max(0, size.height - 24) / height);
  const remaining = useMemo(() => maxPoints - strokes.reduce((total, stroke) => total + stroke.points.length, 0), [strokes]);
  const isDirty = strokes !== scene.elements;
  const exit = () => {
    if (!isDirty) return close();
    Alert.alert(t('Odrzucić szkic?', 'Discard drawing?'), undefined, [
      { text: t('Anuluj', 'Cancel'), style: 'cancel' },
      { text: t('Odrzuć', 'Discard'), style: 'destructive', onPress: close },
    ]);
  };
  useBack(exit);
  const point = (e: GestureResponderEvent): Point => [
    Math.min(width, Math.max(0, e.nativeEvent.locationX / scale)),
    Math.min(height, Math.max(0, e.nativeEvent.locationY / scale)),
  ];
  const finish = () => {
    if (frame.current !== undefined) {
      cancelAnimationFrame(frame.current);
      frame.current = undefined;
    }
    const stroke = current.current;
    if (stroke) setStrokes(items => [...items, stroke]);
    current.current = undefined;
    setDrawing(undefined);
  };
  const saveDrawing = () => {
    if (media && !isDirty) return close();
    const value = { ...scene, elements: strokes };
    if (save({ id: media?.id ?? randomUUID(), kind: 'sheet', title: media?.title ?? 'Canvas', files: [
      { mime: 'application/vnd.notatnik.sheet+json', data: Buffer.from(JSON.stringify(value)).toString('base64') },
      { mime: 'image/jpeg', data: preview(value), page: 0 },
    ] })) close();
  };
  return <Layer tabletMaxWidth={1200}>
    <View style={styles.top}>
      <Action icon="close" label={t('Zamknij', 'Close')} onPress={exit} />
      <Txt style={[styles.grow, { fontWeight: '700' }]} numberOfLines={1}>{media?.title ?? 'Canvas'}</Txt>
      <Action icon="arrow-undo-outline" label={t('Cofnij kreskę', 'Undo stroke')} disabled={!strokes.length} onPress={() => setStrokes(items => items.slice(0, -1))} />
      <Button label={t('Gotowe', 'Done')} onPress={saveDrawing} />
    </View>
    <View onLayout={e => setSize(e.nativeEvent.layout)} style={[styles.grow, styles.center, { backgroundColor: c.wash }]}>
      {scale > 0 && <View style={{ width: width * scale, height: height * scale, backgroundColor: '#fff',
        borderRadius: 9, overflow: 'hidden', elevation: 3 }}
        onStartShouldSetResponder={() => remaining > 1}
        onResponderGrant={e => {
          const stroke: Stroke = { id: randomUUID(), type: 'freedraw', points: [point(e)], x: 0, y: 0, strokeWidth: 3, strokeColor: ink };
          current.current = stroke;
          setDrawing({ ...stroke, points: stroke.points.slice() });
        }}
        onResponderMove={e => {
          const stroke = current.current;
          if (!stroke || stroke.points.length >= remaining) return;
          const next = point(e);
          const last = stroke.points[stroke.points.length - 1];
          if (Math.hypot(next[0] - last[0], next[1] - last[1]) < 3) return;
          stroke.points.push(next);
          if (frame.current === undefined) {
            frame.current = requestAnimationFrame(() => {
              frame.current = undefined;
              setDrawing({ ...stroke, points: stroke.points.slice() });
            });
          }
        }}
        onResponderRelease={finish} onResponderTerminate={finish}>
        <View pointerEvents="none" style={{ flex: 1 }}>
          <InkLayer strokes={strokes} scale={scale} />
          {drawing && <InkLayer strokes={[drawing]} scale={scale} />}
          {!strokes.length && !drawing && <View style={[styles.grow, styles.center, { opacity: 0.45 }]}>
            <Icon name="pencil-outline" size={24} color="#79797e" />
          </View>}
        </View>
      </View>}
    </View>
  </Layer>;
}
