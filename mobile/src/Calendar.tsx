import { useEffect, useMemo, useState } from 'react';
import { FlatList, Pressable, ScrollView, StyleSheet, View } from 'react-native';
import { advance, formatDate, monthDays, nextDates, today, type Rhythm, type Tag, type Unit } from './dates';
import { execute } from './native';
import type { Note, Occurrence } from './model';
import { polishCountForm, snippet } from './text';
import { extractTimesSkipping, splitTextByTimeMatches } from './timeNlp';
import { Action, Button, Field, Icon, Segments, Sheet, Txt, dockClearance, pageInset, styles, useUI } from './ui';
import { PrivacyBadge } from './Privacy';

export function Grid({ selected, visibleDay = selected, choose, browse = choose, marks }: {
  selected: string; visibleDay?: string; choose: (date: string) => void; browse?: (date: string) => void; marks?: Set<string>;
}) {
  const { t, language, c } = useUI();
  const month = visibleDay.slice(0, 7);
  const now = today();
  const shift = (n: number) => browse(advance(visibleDay, { every: 1, unit: 'm' }, n));
  const first = `${month}-01`;
  const days = monthDays(month);
  const leading = days.indexOf(first);
  return <View style={{ gap: marks ? 8 : 4 }}>
    <View style={[styles.row, { gap: 5 }]}>
      <Txt style={[styles.grow, { fontWeight: '700', fontSize: marks ? 27 : 18, letterSpacing: marks ? -1.2 : -0.5, textTransform: 'capitalize' }]}>
        {formatDate(visibleDay, language, { month: 'long' })}
        <Txt muted style={{ fontSize: marks ? 17 : 15, fontWeight: '400' }}>{'  '}{month.slice(0, 4)}</Txt>
      </Txt>
      {marks && <Button label={t('Dziś', 'Today')} onPress={() => choose(now)} />}
      <Action disabled={month === '0001-01'} icon="chevron-back" label={t('Poprzedni miesiąc', 'Previous month')} onPress={() => shift(-1)}
        size={18} color={c.dim} style={{ width: 40, backgroundColor: marks ? c.wash : undefined }} />
      <Action disabled={month === '9999-12'} icon="chevron-forward" label={t('Następny miesiąc', 'Next month')} onPress={() => shift(1)}
        size={18} color={c.dim} style={{ width: 40, backgroundColor: marks ? c.wash : undefined }} />
    </View>
    <View style={{ flexDirection: 'row', marginVertical: 6 }}>
      {t('Pn Wt Śr Cz Pt So Nd', 'Mo Tu We Th Fr Sa Su').split(' ').map(d =>
        <Txt key={d} muted style={{ flex: 1, textAlign: 'center', fontSize: 13, fontWeight: '500' }}>{d}</Txt>)}
    </View>
    {Array.from({ length: days.length / 7 }, (_, row) => <View key={row} style={{ flexDirection: 'row' }}>
      {days.slice(row * 7, row * 7 + 7).map((current, col) => {
        const date = current || advance(first, { every: 1, unit: 'd' }, row * 7 + col - leading);
        if (!/^\d{4}-\d{2}-\d{2}$/.test(date) || date.startsWith('0000')) return <View key={col} style={styles.grow} />;
        const active = date === selected;
        return <Pressable key={col} onPress={() => choose(date)} accessibilityLabel={date} accessibilityRole="button"
          accessibilityState={{ selected: active }} style={[styles.grow, styles.center, { minHeight: 40, paddingBottom: marks ? 5 : 0 }]}>
            <View style={[styles.center, { backgroundColor: active ? c.accent : date === now ? c.tint : 'transparent', minHeight: 36, minWidth: 36, borderRadius: 18 }]}>
              <Txt style={{ color: active ? c.paper : date === now ? c.accent : current ? c.ink : c.dim,
                opacity: current || active || date === now ? 1 : 0.62, fontSize: 17, fontVariant: ['tabular-nums'],
                fontWeight: active || date === now ? '600' : '400' }}>{+date.slice(-2)}</Txt>
            </View>
            {marks?.has(date) && <View style={{ position: 'absolute', bottom: 0, width: 5, height: 5, borderRadius: 3, backgroundColor: c.accent }} />}
        </Pressable>;
      })}
    </View>)}
  </View>;
}

const presets: [Rhythm | undefined, Rhythm][] = [
  [undefined, { every: 1, unit: 'd' }],
  [{ every: 3, unit: 'd' }, { every: 1, unit: 'w' }],
  [{ every: 2, unit: 'w' }, { every: 1, unit: 'm' }],
];

export function DateSheet({ value, allowRemove = !!value, apply, close, title, recurrence = true }: {
  value?: Tag; allowRemove?: boolean; apply: (tag?: Tag) => void; close: () => void;
  title?: string; recurrence?: boolean;
}) {
  const { c, t, language } = useUI();
  const [date, setDate] = useState(value?.date ?? today());
  const [visibleDay, setVisibleDay] = useState(date);
  const [showRepeat, setShowRepeat] = useState(false);
  const [repeat, setRepeat] = useState(!!value?.rhythm);
  const [unit, setUnit] = useState<Unit>(value?.rhythm?.unit ?? 'd');
  const [input, setInput] = useState(String(value?.rhythm?.every ?? 1));
  const every = Math.min(365, Math.max(1, Number(input) || 1));
  const rhythm = repeat ? { every, unit } : undefined;
  const choose = (next: string) => { setDate(next); setVisibleDay(next); };
  const returnToDate = () => setShowRepeat(false);
  const describe = (r?: Rhythm) => {
    if (!r) return t('Nie powtarzaj', 'Does not repeat');
    if (r.every === 1) return {
      d: t('Codziennie', 'Daily'),
      w: t('Co tydzień', 'Weekly'),
      m: t('Co miesiąc', 'Monthly'),
    }[r.unit];
    const words = {
      d: 'dni',
      w: polishCountForm(r.every, 'tydzień', 'tygodnie', 'tygodni'),
      m: polishCountForm(r.every, 'miesiąc', 'miesiące', 'miesięcy'),
    };
    const english = { d: 'days', w: 'weeks', m: 'months' }[r.unit];
    return t(`Co ${r.every} ${words[r.unit]}`, `Every ${r.every} ${english}`);
  };
  const upcoming = showRepeat && rhythm ? nextDates(date, rhythm, today()) : [];
  return <Sheet title={showRepeat ? formatDate(date, language, { day: 'numeric', month: 'long', year: 'numeric' }) : title ?? t('Data w tekście', 'Inline date')}
    back={showRepeat ? returnToDate : undefined} close={close}
    footer={<View style={[styles.row, { gap: 4, paddingTop: 10, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line }]}>
      <Button quiet={showRepeat} label={showRepeat ? t('Zmień datę', 'Change date') : t('Dzisiaj', 'Today')}
        onPress={showRepeat ? returnToDate : () => choose(today())} style={{ paddingLeft: 0 }} />
      <View style={styles.grow} />
      {allowRemove && !showRepeat && <Action icon="trash-outline" label={t('Usuń datę', 'Remove date')} color={c.dim} size={19} onPress={() => apply()} />}
      <Button label={t('Gotowe', 'Done')} solid style={{ borderRadius: 10, paddingHorizontal: 23 }} onPress={() => apply({ date, rhythm })} />
    </View>}>
    {!showRepeat ? <>
      <Grid selected={date} visibleDay={visibleDay} choose={choose} browse={setVisibleDay} />
      {recurrence && <Pressable accessibilityRole="button" onPress={() => setShowRepeat(true)}
        style={[styles.row, { minHeight: 44, gap: 8, paddingTop: 5, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line }]}>
        <Icon name="sync-outline" size={18} color={c.dim} />
        <Txt style={styles.grow}>{t('Powtarzaj', 'Repeat')}</Txt>
        <Txt style={{ color: c.accent, fontSize: 14 }}>{describe(rhythm)}</Txt>
        <Icon name="chevron-forward" size={14} color={c.dim} />
      </Pressable>}
    </> : <>
      <View style={[styles.row, { gap: 8, marginBottom: 4 }]}>
        <Icon name="sync-outline" size={22} color={c.accent} />
        <Txt style={[styles.heading, styles.grow, { fontSize: 23 }]}>{describe(rhythm)}</Txt>
      </View>
      <View style={{ gap: 6 }}>
        {presets.map((pair, row) => <View key={row} style={[styles.row, { gap: 6, alignItems: 'stretch' }]}>
          {pair.map((r, col) => {
            const active = rhythm?.unit === r?.unit && rhythm?.every === r?.every;
            return <Pressable key={col} accessibilityRole="button" accessibilityState={{ selected: active }}
              onPress={() => {
                setRepeat(!!r);
                setUnit(r?.unit ?? 'd');
                setInput(String(r?.every ?? 1));
              }}
              style={({ pressed }) => [styles.grow, styles.center, { minHeight: 44, paddingHorizontal: 6, borderRadius: 11,
                borderWidth: 1, borderColor: active ? `${c.accent}40` : 'transparent', backgroundColor: active ? c.tint : c.wash,
                opacity: pressed ? 0.65 : 1 }]}>
              <Txt style={{ color: active ? c.accent : c.ink, fontWeight: '500', fontSize: 15, textAlign: 'center' }}>{describe(r)}</Txt>
            </Pressable>;
          })}
        </View>)}
      </View>
      <View style={[styles.row, { marginTop: 6 }]}>
        <Txt style={styles.grow}>{t('Powtarzaj co:', 'Repeat every:')}</Txt>
        <View style={[styles.row, { gap: 0, backgroundColor: c.wash, borderRadius: 12 }]}>
          <Action icon="remove" label={t('Mniej', 'Decrease')} disabled={every <= 1} onPress={() => { setRepeat(true); setInput(String(every - 1)); }} />
          <Field keyboardType="number-pad" selectTextOnFocus accessibilityLabel={t('Odstęp 1–365', 'Interval 1–365')}
            style={{ width: 52, minHeight: 44, paddingHorizontal: 0, paddingVertical: 0, textAlign: 'center', fontWeight: '600', fontVariant: ['tabular-nums'] }}
            value={input} maxLength={3} onChangeText={text => {
              const digits = text.replace(/\D/g, '');
              setInput(digits ? String(Math.max(1, Math.min(365, Number(digits)))) : '');
              setRepeat(true);
            }} onBlur={() => setInput(String(every))} />
          <Action icon="add" label={t('Więcej', 'Increase')} disabled={every >= 365} onPress={() => { setRepeat(true); setInput(String(every + 1)); }} />
        </View>
      </View>
      <Segments<Unit> value={rhythm?.unit ?? null} onChange={next => { setUnit(next); setRepeat(true); }} items={[[ 'd', t('Dni', 'Days') ], [ 'w', t('Tygodnie', 'Weeks') ], [ 'm', t('Miesiące', 'Months') ]]} />
      <View style={{ minHeight: 48, paddingTop: 2, gap: 4 }}>
        <Txt muted style={styles.small}>{!rhythm ? t('Tylko w wybranym dniu.', 'Only on the selected day.')
          : upcoming.length ? t('Kolejne terminy', 'Next dates') : t('Brak kolejnych terminów.', 'No upcoming dates.')}</Txt>
        {upcoming.length > 0 && <View style={[styles.row, { flexWrap: 'wrap', justifyContent: 'space-between', gap: 6 }]}>
          {upcoming.map(d => <Txt key={d} style={{ fontSize: 14, fontWeight: '500' }}>
            {formatDate(d, language, { day: 'numeric', month: 'short', ...(d.slice(0, 4) !== date.slice(0, 4) && { year: '2-digit' }) })}
          </Txt>)}
        </View>}
      </View>
    </>}
  </Sheet>;
}

export function Calendar({ notes, open, expanded, split }: {
  notes: Note[]; open: (note: Note, line: number, column: number) => void; expanded: boolean; split: boolean;
}) {
  const { c, language, t } = useUI();
  const [date, setDate] = useState(today);
  const month = date.slice(0, 7);
  const [events, setEvents] = useState<Occurrence[]>([]);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let live = true;
    setError(false);
    execute({ op: 'calendar', month }).then((result: Occurrence[]) => {
      if (live) setEvents(result);
    }).catch(() => { if (live) setError(true); });
    return () => { live = false; };
  }, [month, notes, retry]);
  const byId = useMemo(() => new Map(notes.map(note => [note.id, note])), [notes]);
  const agenda = useMemo(() => {
    const visible = events.filter(e => byId.has(e.id) && e.date.startsWith(month));
    return [...visible.filter(e => e.date === date), ...visible.filter(e => e.date !== date)];
  }, [byId, month, date, events]);
  const monthGrid = <Grid selected={date} choose={setDate} marks={new Set(agenda.map(e => e.date))} />;
  return <View style={[styles.grow, split && calendarStyles.split]}>
    {split && <ScrollView style={calendarStyles.month} contentContainerStyle={calendarStyles.monthContent}>
      {monthGrid}
    </ScrollView>}
    <FlatList style={[styles.grow, split && { borderLeftWidth: StyleSheet.hairlineWidth, borderColor: c.line }]}
      contentContainerStyle={{ paddingHorizontal: pageInset, paddingTop: split ? 18 : 8, paddingBottom: expanded ? 28 : dockClearance }}
      data={error ? [] : agenda} keyExtractor={(e, i) => `${e.date}:${e.id}:${e.line}:${i}`}
      ListHeaderComponent={<>
        {!split && monthGrid}
        {error ? <Button label={t('Nie wczytano. Ponów', 'Could not load. Retry')} onPress={() => setRetry(n => n + 1)} /> : <>
          <Txt accessibilityRole="header" style={[styles.heading, { marginBottom: 8 }, !split && {
            marginTop: 26, paddingTop: 22, borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line,
          }]}>{formatDate(date, language, { weekday: 'long', day: 'numeric', month: 'long' })}</Txt>
          {agenda[0]?.date !== date && <Txt muted>{t('Nie ma wpisów na ten dzień.', 'No entries for this day.')}</Txt>}
        </>}
      </>}
      renderItem={({ item: e, index: i }) => {
        const note = byId.get(e.id)!;
        return <View>
          {e.date !== date && e.date !== agenda[i - 1]?.date &&
            <Txt muted style={{ marginTop: 20, fontWeight: '600' }}>{formatDate(e.date, language)}</Txt>}
          <Pressable accessibilityRole="button" onPress={() => open(note, e.line, e.column)}
            style={{ paddingVertical: 10, gap: 6, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
            <View style={[styles.row, { gap: 7 }]}>
              {!!note.emoji && <Txt style={{ fontSize: 18 }}>{note.emoji}</Txt>}
              <Txt numberOfLines={1} style={[styles.grow, { fontWeight: '600' }]}>{note.title || t('Bez tytułu', 'Untitled')}</Txt>
              {note.hidden && <PrivacyBadge />}
              {!!e.timeLabel && <View style={[styles.row, { gap: 4, paddingHorizontal: 8, height: 22, borderRadius: 7, backgroundColor: c.tint }]}>
                <Icon name="time-outline" size={12} color={c.accent} />
                <Txt style={{ fontSize: 12.5, fontWeight: '700', color: c.accent, fontVariant: ['tabular-nums'] }}>{e.timeLabel}</Txt>
              </View>}
              <Icon name="chevron-forward" size={14} color={c.dim} />
            </View>
            {!!e.line && (() => {
              const text = snippet(e.text, language, true);
              const matches = e.timeLabel ? extractTimesSkipping(text) : [];
              const segs = splitTextByTimeMatches(text, 0, matches);
              const timeBg = `${c.accent}2e`;
              return <Txt style={{ color: c.copy, lineHeight: 24 }}>
                {segs.map(seg => seg.highlighted ? <Txt key={seg.key} style={{ color: c.copy, backgroundColor: timeBg }}>{seg.text}</Txt> : seg.text)}
              </Txt>;
            })()}
          </Pressable>
        </View>;
      }} />
  </View>;
}

const calendarStyles = StyleSheet.create({
  split: { flexDirection: 'row' },
  month: { flex: 1, maxWidth: 470 },
  monthContent: { paddingHorizontal: pageInset, paddingTop: 12, paddingBottom: 28 },
});
