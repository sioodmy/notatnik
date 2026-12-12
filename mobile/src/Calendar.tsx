import { useEffect, useMemo, useState } from 'react';
import { FlatList, Pressable, View } from 'react-native';
import { advance, formatDate, monthDays, nextDates, today, type Rhythm, type Tag, type Unit } from './dates';
import { execute } from './native';
import type { Note, Occurrence } from './model';
import { snippet } from './text';
import { Action, Button, Field, Row, Segments, Sheet, Txt, styles, useUI } from './ui';

function Grid({ selected, choose, marks }: { selected: string; choose: (date: string) => void; marks?: Set<string> }) {
  const { t, language, c } = useUI();
  const month = selected.slice(0, 7);
  const now = today();
  const shift = (n: number) => choose(advance(selected, { every: 1, unit: 'm' }, n));
  return <View>
    <View style={styles.row}>
      <Txt style={[styles.grow, { fontWeight: '600', fontSize: 18, textTransform: 'capitalize' }]}>
        {formatDate(selected, language, { month: 'long', year: 'numeric' })}
      </Txt>
      <Button label={t('Dziś', 'Today')} onPress={() => choose(now)} />
      <Action disabled={month === '0001-01'} icon="chevron-back" label={t('Poprzedni miesiąc', 'Previous month')} onPress={() => shift(-1)} />
      <Action disabled={month === '9999-12'} icon="chevron-forward" label={t('Następny miesiąc', 'Next month')} onPress={() => shift(1)} />
    </View>
    <View style={{ flexDirection: 'row', marginVertical: 6 }}>
      {t('Pn Wt Śr Cz Pt So Nd', 'Mo Tu We Th Fr Sa Su').split(' ').map(d =>
        <Txt key={d} muted style={{ flex: 1, textAlign: 'center', fontSize: 12, fontWeight: '600' }}>{d}</Txt>)}
    </View>
    <View style={{ flexDirection: 'row', flexWrap: 'wrap' }}>
      {monthDays(month).map((date, i) => {
        const active = date === selected;
        return <View key={i} style={{ width: '14.28571%', height: 42 }}>
          {!!date && <Pressable onPress={() => choose(date)} accessibilityLabel={date} accessibilityRole="button"
            accessibilityState={{ selected: active }} style={[styles.grow, styles.center]}>
            <View style={[styles.center, { backgroundColor: active ? c.button : date === now ? c.tint : 'transparent', height: 36, width: 36, borderRadius: 18 }]}>
              <Txt style={{ color: active ? '#fff' : date === now ? c.accent : i % 7 > 4 ? c.dim : c.ink, fontWeight: active || date === now ? '600' : '400' }}>{+date.slice(-2)}</Txt>
              {marks?.has(date) && <View style={{ position: 'absolute', bottom: 1, width: 5, height: 5, borderRadius: 3, backgroundColor: active ? '#fff' : c.accent }} />}
            </View>
          </Pressable>}
        </View>;
      })}
    </View>
  </View>;
}

const presets: Rhythm[] = [
  { every: 1, unit: 'd' }, { every: 3, unit: 'd' }, { every: 1, unit: 'w' },
  { every: 2, unit: 'w' }, { every: 1, unit: 'm' },
];

export function DateSheet({ value, apply, close }: { value?: Tag; apply: (tag?: Tag) => void; close: () => void }) {
  const { c, t, language } = useUI();
  const [date, choose] = useState(value?.date ?? today());
  const [repeat, setRepeat] = useState(!!value?.rhythm);
  const [unit, setUnit] = useState<Unit>(value?.rhythm?.unit ?? 'd');
  const [input, setInput] = useState(String(value?.rhythm?.every ?? 1));
  const every = Math.min(365, Math.max(1, Number(input) || 1));
  const rhythm = repeat ? { every, unit } : undefined;
  return <Sheet title={t('Data w tekście', 'Inline date')} close={close} footer={<View style={styles.row}>
    {value && <Button label={t('Usuń', 'Remove')} onPress={() => apply()} />}
    <Button label={t('Gotowe', 'Done')} solid style={styles.grow} onPress={() => apply({ date, rhythm })} />
  </View>}>
    <Grid selected={date} choose={choose} />
    <Segments<number> value={+repeat} onChange={i => setRepeat(!!i)} items={[[0, t('Jednorazowo', 'Once')], [1, t('Powtarzaj', 'Repeat')]]} />
    {rhythm && <>
      <View style={[styles.row, { gap: 5 }]}>
        {presets.map(r => {
          const active = unit === r.unit && every === r.every;
          return <Pressable key={r.every + r.unit} accessibilityRole="button" accessibilityState={{ selected: active }}
            onPress={() => { setUnit(r.unit); setInput(String(r.every)); }}
            style={[styles.grow, styles.center, { minHeight: 40, borderRadius: 14, backgroundColor: active ? c.tint : c.wash }]}>
            <Txt style={{ color: active ? c.accent : c.ink, fontWeight: '600', fontSize: 14 }}>{r.every}{r.unit}</Txt>
          </Pressable>;
        })}
      </View>
      <View style={[styles.row, { justifyContent: 'center' }]}>
        <Txt style={styles.grow}>{t('Co', 'Every')}</Txt>
        <Action icon="remove" active label={t('Mniej', 'Decrease')} disabled={every <= 1} onPress={() => setInput(String(every - 1))} />
        <Field keyboardType="number-pad" selectTextOnFocus accessibilityLabel={t('Odstęp 1–365', 'Interval 1–365')}
          style={{ width: 70, textAlign: 'center', fontWeight: '600', fontVariant: ['tabular-nums'] }}
          value={input} maxLength={3} onChangeText={v => setInput(v ? String(Math.max(1, Math.min(365, Number(v.replace(/\D/g, ''))))) : '')}
          onBlur={() => setInput(String(every))} />
        <Action icon="add" active label={t('Więcej', 'Increase')} disabled={every >= 365} onPress={() => setInput(String(every + 1))} />
      </View>
      <Segments<Unit> value={unit} onChange={setUnit} items={[[ 'd', t('Dni', 'Days') ], [ 'w', t('Tygodnie', 'Weeks') ], [ 'm', t('Miesiące', 'Months') ]]} />
      <Txt muted style={styles.small}>{t('Kolejne daty: ', 'Next dates: ')}
        <Txt style={styles.small}>{nextDates(date, rhythm, today()).map(d => formatDate(d, language, { day: 'numeric', month: 'short', year: 'numeric' })).join('  ·  ')}</Txt>
      </Txt>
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
  return <FlatList contentContainerStyle={{ paddingHorizontal: 20, paddingBottom: 36 }}
    data={error ? [] : agenda} keyExtractor={(e, i) => `${e.date}:${e.id}:${e.line}:${i}`}
    ListHeaderComponent={<>
      <Grid selected={date} choose={setDate} marks={new Set(agenda.map(e => e.date))} />
      {error ? <Button label={t('Nie wczytano. Ponów', 'Could not load. Retry')} onPress={() => setRetry(n => n + 1)} /> : <>
        <Txt style={[styles.heading, { marginTop: 20, marginBottom: 8 }]}>{formatDate(date, language, { weekday: 'long', day: 'numeric', month: 'long' })}</Txt>
        {agenda[0]?.date !== date && <Txt muted>{t('Nie ma wpisów na ten dzień.', 'No entries for this day.')}</Txt>}
      </>}
    </>}
    renderItem={({ item: e, index: i }) => {
        const note = byId.get(e.id)!;
        return <View>
          {e.date !== date && e.date !== agenda[i - 1]?.date &&
            <Txt muted style={{ marginTop: 20, fontWeight: '600' }}>{formatDate(e.date, language)}</Txt>}
          <Row label={snippet(e.text, language, true) || note.title || t('Bez tytułu', 'Untitled')}
            detail={e.line ? `${note.emoji} ${note.title}` : undefined} color={c.accent} icon="calendar-outline" onPress={() => open(note, e.line, e.column)} />
        </View>;
    }} />;
}
