import { useEffect, useMemo, useState } from 'react';
import { FlatList, Pressable, StyleSheet, View } from 'react-native';
import { advance, formatDate, monthDays, nextDates, today, type Rhythm, type Tag, type Unit } from './dates';
import { execute } from './native';
import type { Note, Occurrence } from './model';
import { snippet } from './text';
import { Action, Button, Field, Icon, Segments, Sheet, Txt, dockClearance, pageInset, styles, useUI } from './ui';

function Grid({ selected, visibleDay = selected, choose, browse = choose, marks }: {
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
            <View style={[styles.center, { backgroundColor: active ? c.coral : date === now ? c.tint : 'transparent', minHeight: 36, minWidth: 36, borderRadius: 18 }]}>
              <Txt style={{ color: active ? '#fff' : date === now ? c.accent : current ? c.ink : c.dim,
                opacity: current || active || date === now ? 1 : 0.62, fontSize: 17, fontVariant: ['tabular-nums'],
                fontWeight: active || date === now ? '600' : '400' }}>{+date.slice(-2)}</Txt>
            </View>
            {marks?.has(date) && <View style={{ position: 'absolute', bottom: 0, width: 5, height: 5, borderRadius: 3, backgroundColor: c.coral }} />}
        </Pressable>;
      })}
    </View>)}
  </View>;
}

const presets: Rhythm[] = [
  { every: 1, unit: 'd' }, { every: 3, unit: 'd' }, { every: 1, unit: 'w' },
  { every: 2, unit: 'w' }, { every: 1, unit: 'm' },
];

export function DateSheet({ value, apply, close }: { value?: Tag; apply: (tag?: Tag) => void; close: () => void }) {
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
  const describe = (r?: Rhythm) => {
    if (!r) return t('Jednorazowo', 'Once');
    const few = new Intl.PluralRules('pl').select(r.every) === 'few';
    const words = {
      d: r.every === 1 ? 'dzień' : 'dni',
      w: r.every === 1 ? 'tydzień' : few ? 'tygodnie' : 'tygodni',
      m: r.every === 1 ? 'miesiąc' : few ? 'miesiące' : 'miesięcy',
    };
    const english = { d: 'day', w: 'week', m: 'month' }[r.unit];
    return r.every === 1 ? t(`Co ${words[r.unit]}`, `Every ${english}`) : t(`Co ${r.every} ${words[r.unit]}`, `Every ${r.every} ${english}s`);
  };
  return <Sheet title={showRepeat ? t('Powtarzaj', 'Repeat') : t('Data w tekście', 'Inline date')} close={close}
    footer={<View style={[styles.row, { gap: 4, paddingTop: 10, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line }]}>
      <Button quiet={showRepeat} label={showRepeat ? t('Zmień datę', 'Change date') : t('Dzisiaj', 'Today')}
        onPress={() => showRepeat ? setShowRepeat(false) : choose(today())} />
      <View style={styles.grow} />
      {value && !showRepeat && <Action icon="trash-outline" label={t('Usuń datę', 'Remove date')} color={c.dim} size={19} onPress={() => apply()} />}
      <Button label={t('Gotowe', 'Done')} solid style={{ borderRadius: 10, paddingHorizontal: 23 }} onPress={() => apply({ date, rhythm })} />
    </View>}>
    {!showRepeat ? <>
      <Grid selected={date} visibleDay={visibleDay} choose={choose} browse={setVisibleDay} />
      <Pressable accessibilityRole="button" onPress={() => setShowRepeat(true)}
        style={[styles.row, { minHeight: 44, gap: 8, paddingTop: 5, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: c.line }]}>
        <Icon name="sync-outline" size={18} color={c.dim} />
        <Txt style={styles.grow}>{t('Powtarzaj', 'Repeat')}</Txt>
        <Txt style={{ color: c.accent, fontSize: 14 }}>{describe(rhythm)}</Txt>
        <Icon name="chevron-forward" size={14} color={c.dim} />
      </Pressable>
    </> : <>
      <View style={[styles.row, { gap: 8 }]}>
        <Icon name="sync-outline" size={21} color={c.coral} />
        <Txt style={styles.heading}>{describe(rhythm)}</Txt>
      </View>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap' }}>
        {[undefined, ...presets].map((r, i) => {
          const active = rhythm?.unit === r?.unit && rhythm?.every === r?.every;
          return <View key={i} style={{ width: '50%', padding: 3 }}>
            <Pressable accessibilityRole="button" accessibilityState={{ selected: active }}
              onPress={() => { setRepeat(!!r); if (r) { setUnit(r.unit); setInput(String(r.every)); } }}
              style={[styles.center, { minHeight: 44, paddingHorizontal: 5, borderRadius: 11, backgroundColor: active ? c.tint : c.wash }]}>
              <Txt style={{ color: active ? c.accent : c.ink, fontWeight: '500', fontSize: 15, textAlign: 'center' }}>{describe(r)}</Txt>
            </Pressable>
          </View>;
        })}
      </View>
      <View style={styles.row}>
        <Txt style={styles.grow}>{t('Własny rytm', 'Custom interval')}</Txt>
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
      <Segments<Unit> value={unit} onChange={next => { setUnit(next); setRepeat(true); }} items={[[ 'd', t('Dni', 'Days') ], [ 'w', t('Tygodnie', 'Weeks') ], [ 'm', t('Miesiące', 'Months') ]]} />
      {rhythm && <Txt muted style={styles.small}>{t('Kolejne daty: ', 'Next dates: ')}
        <Txt style={styles.small}>{nextDates(date, rhythm, today()).map(d => formatDate(d, language, { day: 'numeric', month: 'short', year: 'numeric' })).join('  ·  ')}</Txt>
      </Txt>}
    </>}
  </Sheet>;
}

export function Calendar({ notes, open }: { notes: Note[]; open: (note: Note, line: number, column: number) => void }) {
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
  return <FlatList contentContainerStyle={{ paddingHorizontal: pageInset, paddingTop: 8, paddingBottom: dockClearance }}
    data={error ? [] : agenda} keyExtractor={(e, i) => `${e.date}:${e.id}:${e.line}:${i}`}
    ListHeaderComponent={<>
      <Grid selected={date} choose={setDate} marks={new Set(agenda.map(e => e.date))} />
      {error ? <Button label={t('Nie wczytano. Ponów', 'Could not load. Retry')} onPress={() => setRetry(n => n + 1)} /> : <>
        <Txt style={[styles.heading, { marginTop: 26, paddingTop: 22, marginBottom: 8, borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line }]}>{formatDate(date, language, { weekday: 'long', day: 'numeric', month: 'long' })}</Txt>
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
              <Icon name="chevron-forward" size={14} color={c.dim} />
            </View>
            {!!e.line && <Txt style={{ color: c.copy, lineHeight: 24 }}>{snippet(e.text, language, true)}</Txt>}
          </Pressable>
        </View>;
    }} />;
}
