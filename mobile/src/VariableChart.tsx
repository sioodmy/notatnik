import { memo, useMemo, useState } from 'react';
import { LinearGradient } from 'expo-linear-gradient';
import { PanResponder, Pressable, StyleSheet, View } from 'react-native';
import { Txt, styles, useUI } from './ui';
import { valueLabel, type VariableChange } from './variables';

type Series = { name: string; color: string; entries: readonly VariableChange[] };
type Sample = { time: number; value?: number };
type PlotPoint = { x: number; y: number };
const height = 152;
const axisWidth = 62;

function valueAt(points: readonly Sample[], time: number) {
  let lo = 0;
  let hi = points.length;
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2);
    if (points[mid].time <= time) lo = mid + 1;
    else hi = mid;
  }
  return points[lo - 1]?.value;
}

function plotSegments(points: readonly Sample[], x: (time: number) => number, y: (value: number) => number) {
  const segments: PlotPoint[][] = [];
  let segment: PlotPoint[] = [];
  for (const point of points) {
    const nextX = x(point.time);
    const previous = segment.at(-1);
    if (previous && nextX !== previous.x) segment.push({ x: nextX, y: previous.y });
    if (point.value === undefined) {
      if (segment.length) segments.push(segment);
      segment = [];
    } else {
      const nextY = y(point.value);
      if (!previous || previous.y !== nextY) segment.push({ x: nextX, y: nextY });
    }
  }
  if (segment.length) segments.push(segment);
  return segments;
}

// Keep the first, last and extreme points for each small span of screen space.
function reduceSegment(points: readonly PlotPoint[], bucketWidth: number) {
  const result: PlotPoint[] = [];
  for (let start = 0; start < points.length;) {
    let end = start + 1;
    let low = start;
    let high = start;
    const bucket = Math.floor(points[start].x / bucketWidth);
    while (end < points.length && Math.floor(points[end].x / bucketWidth) === bucket) {
      if (points[end].y < points[low].y) low = end;
      if (points[end].y > points[high].y) high = end;
      end++;
    }
    const selected = [...new Set([start, low, high, end - 1])].sort((a, b) => a - b);
    for (const index of selected) result.push(points[index]);
    start = end;
  }
  return result;
}

export const VariableChart = memo(function VariableChart({ series, cutoff, now }: {
  series: Series[]; cutoff: number; now: number;
}) {
  const { c, t, language } = useUI();
  const [width, setWidth] = useState(0);
  const [cursor, setCursor] = useState<number>();
  const scrub = useMemo(() => PanResponder.create({
    onMoveShouldSetPanResponder: (_event, { dx, dy }) => Math.abs(dx) > 8 && Math.abs(dx) > Math.abs(dy) * 1.3,
    onPanResponderGrant: event => setCursor(event.nativeEvent.locationX),
    onPanResponderMove: event => setCursor(event.nativeEvent.locationX),
    onPanResponderTerminate: () => setCursor(undefined),
  }), []);
  const chart = useMemo(() => {
    let first = Infinity;
    let last = 0;
    for (const { entries } of series) {
      const entry = entries.find(change => typeof change.chip.value === 'number');
      if (entry) first = Math.min(first, entry.modified);
      last = Math.max(last, entries.at(-1)?.modified ?? 0);
    }
    if (first === Infinity) return;
    const end = cutoff ? Math.max(last, now) : last;
    const start = cutoff || Math.max(0, Math.min(first, end - 60_000));
    let low = Infinity;
    let high = -Infinity;
    const lines = series.flatMap(({ name, color, entries }) => {
      const points: Sample[] = [];
      let prior: Sample | undefined;
      for (const change of entries) {
        if (change.chip.problem) continue;
        const value = typeof change.chip.value === 'number' ? change.chip.value : undefined;
        if (change.modified < start) {
          prior = { time: start, value };
          continue;
        }
        if (!points.length && prior?.value !== undefined) points.push(prior);
        points.push({ time: change.modified, value });
      }
      if (!points.length && prior?.value !== undefined) points.push(prior);
      const tail = points.at(-1);
      if (tail?.value !== undefined && tail.time < end) points.push({ time: end, value: tail.value });
      let numeric = false;
      for (const { value } of points) {
        if (value === undefined) continue;
        numeric = true;
        low = Math.min(low, value);
        high = Math.max(high, value);
      }
      return numeric ? [{ name, color, points }] : [];
    });
    if (!lines.length) return;
    const scale = Math.max(Math.abs(low), Math.abs(high), Number.MIN_VALUE);
    const min = low / scale;
    const max = high / scale;
    const span = max - min;
    const duration = Math.max(1, end - start);
    const x = (time: number) => width * (time - start) / duration;
    const y = (value: number) => span ? height * (1 - (value / scale - min) / span) : height / 2;
    const ticks = Array.from({ length: 4 }, (_, i) => span
      ? valueLabel(Math.max(min, max - i / 3 * span) * scale) : i === 0 ? valueLabel(high) : '');
    return {
      start, end, duration, y, ticks, flat: span === 0,
      lines: lines.map(line => ({
        ...line, segments: width > 0 ? plotSegments(line.points, x, y)
          .map(segment => reduceSegment(segment, Math.max(3, width / 100))) : [],
      })),
    };
  }, [series, cutoff, now, width]);
  if (!chart) return null;
  const { start, end, duration, lines, y, ticks, flat } = chart;
  const fraction = cursor === undefined || !width ? undefined : Math.max(0, Math.min(1, cursor / width));
  const cursorTime = fraction === undefined ? undefined : start + Math.round(fraction * duration);
  const cursorValues = cursorTime === undefined ? [] : lines.map(line => valueAt(line.points, cursorTime));
  const date = new Intl.DateTimeFormat(language, duration < 86_400_000
    ? { day: 'numeric', month: 'short', hour: 'numeric', minute: '2-digit' }
    : { day: 'numeric', month: 'short', year: 'numeric' });
  const detail = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' });
  return <View style={{ borderWidth: StyleSheet.hairlineWidth, borderColor: c.line, borderRadius: 16, paddingHorizontal: 10, paddingVertical: 8, gap: 8 }}>
    <View style={[styles.row, { minHeight: 18, gap: 7, overflow: 'hidden' }]}>
      {cursorTime !== undefined && <Txt muted style={styles.small}>{detail.format(cursorTime)}</Txt>}
      {lines.map(({ name, color }, index) => cursorValues[index] !== undefined &&
        <Txt key={name} numberOfLines={1} style={[styles.small, { color, flexShrink: 1 }]}>
          {name} {valueLabel(cursorValues[index]!)}
        </Txt>)}
    </View>
    <View style={[styles.row, { alignItems: 'stretch', paddingTop: 6 }]}>
      <View style={{ flex: 1, height }} onLayout={event => setWidth(event.nativeEvent.layout.width)} {...scrub.panHandlers}>
        <Pressable accessibilityRole="adjustable" accessibilityLabel={t('Wykres historii wartości', 'Value history chart')}
          accessibilityActions={[{ name: 'decrement' }, { name: 'increment' }]}
          onAccessibilityAction={({ nativeEvent }) => setCursor(previous => Math.max(0, Math.min(width,
            (previous ?? 0) + (nativeEvent.actionName === 'increment' ? width / 10 : -width / 10))))}
          onPress={event => setCursor(event.nativeEvent.locationX)} style={StyleSheet.absoluteFill}>
          <View pointerEvents="none" style={StyleSheet.absoluteFill}>
            <LinearGradient colors={[`${c.accent}0e`, `${c.accent}00`]} style={StyleSheet.absoluteFill} />
            {ticks.map((_, i) => <View key={i} style={{
              position: 'absolute', top: i * height / 3, left: 0, right: 0, height: StyleSheet.hairlineWidth, backgroundColor: c.line,
            }} />)}
            {lines.map(({ name, color, segments }) => <View key={name} style={StyleSheet.absoluteFill}>
              {segments.map((segment, i) => segment.length === 1 ? <View key={i} style={{
                position: 'absolute', left: segment[0].x - 3, top: segment[0].y - 3, width: 6, height: 6, borderRadius: 3, backgroundColor: color,
              }} /> : segment.slice(1).map((b, j) => {
                const a = segment[j];
                const dx = b.x - a.x;
                const dy = b.y - a.y;
                const length = Math.hypot(dx, dy);
                return <View key={`${i}:${j}`} style={{
                  position: 'absolute', left: (a.x + b.x - length) / 2, top: (a.y + b.y) / 2 - 1,
                  width: length + 0.6, height: 2, borderRadius: 1, backgroundColor: color,
                  transform: [{ rotate: `${Math.atan2(dy, dx)}rad` }],
                }} />;
              }))}
            </View>)}
            {fraction !== undefined && <>
              <View style={{ position: 'absolute', left: fraction * width, height, width: 1, backgroundColor: c.dim }} />
              {lines.map(({ name, color }, i) => {
                const value = cursorValues[i];
                return value === undefined ? null : <View key={name} style={{
                  position: 'absolute', left: fraction * width - 3, top: y(value) - 3,
                  width: 6, height: 6, borderRadius: 3, backgroundColor: color,
                }} />;
              })}
            </>}
          </View>
        </Pressable>
      </View>
      <View style={{ width: axisWidth, paddingLeft: 8 }}>
        {ticks.map((label, i) => label ? <Txt key={i} numberOfLines={1} muted
          style={{ position: 'absolute', top: (flat ? height / 2 : i * height / 3) - 7, left: 8, right: 0, fontSize: 10 }}>{label}</Txt> : null)}
      </View>
    </View>
    <View style={[styles.row, { justifyContent: 'space-between', paddingRight: axisWidth }]}>
      <Txt muted style={styles.small}>{date.format(start)}</Txt>
      <Txt muted style={styles.small}>{date.format(end)}</Txt>
    </View>
  </View>;
});
