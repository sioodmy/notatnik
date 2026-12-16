import { useState, useRef } from 'react';
import { Alert, Pressable, StyleSheet, View } from 'react-native';
import { advance, formatDate } from './dates';
import type { Routine, RoutineItemEdit } from './model';
import { Action, Button, Field, Icon, Sheet, Txt, styles, useUI } from './ui';

const card = { borderRadius: 19, padding: 14, gap: 8, borderWidth: StyleSheet.hairlineWidth } as const;

export function RoutineCard({ routine, day, check, edit, source, compact, historyCollapsible }: {
  routine: Routine;
  day: string;
  check?: (itemId: string, day: string, checked: boolean) => unknown | Promise<unknown>;
  edit?: () => void;
  source?: { label: string; color: string; open: () => void };
  compact?: boolean;
  historyCollapsible?: boolean;
}) {
  const { c, t, language } = useUI();
  const [selected, inspect] = useState<string>();
  const [historyOpen, setHistoryOpen] = useState(false);
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const active = routine.items.filter(item => !item.archivedOn && item.since <= day);
  const single = active.length === 1 && active[0].label === routine.title;
  const checked = (id: string) => pending[id] ?? !!routine.checks[day]?.includes(id);
  const done = active.filter(item => checked(item.id)).length;
  const weekday = (new Date(`${day}T00:00:00Z`).getUTCDay() + 6) % 7;
  const start = advance(day, { unit: 'd', every: 1 }, -weekday - 15 * 7);
  const showHistory = !compact && (!historyCollapsible || historyOpen);
  const days = Array.from({ length: showHistory ? 16 : 0 }, (_, week) => Array.from({ length: 7 }, (_, row) => {
    const date = advance(start, { unit: 'd', every: 1 }, week * 7 + row);
    const total = routine.items.filter(i => i.since <= date && (!i.archivedOn || date < i.archivedOn)).length;
    const done = date === day ? routine.items.filter(i => checked(i.id)).length : routine.checks[date]?.length ?? 0;
    return { date, total, done };
  }));
  const detail = days.flat().find(cell => cell.date === selected);
  const label = (cell: { date: string; total: number; done: number }) =>
    `${formatDate(cell.date, language)} · ${cell.done}/${cell.total}`;
  const menu = edit && <Action icon="ellipsis-horizontal" size={19} label={t('Edytuj rutynę', 'Edit routine')} onPress={edit} color={c.dim} />;
  return <View style={[card, { borderColor: c.line, backgroundColor: c.sheet }]}>
    {(!single || compact) && <View style={styles.row}>
      <Txt numberOfLines={2} style={[styles.grow, { fontWeight: '600' }]}>{routine.title}</Txt>
      {active.length > 0 && <Txt muted accessibilityLabel={t(`Ukończono ${done} z ${active.length}`, `Completed ${done} of ${active.length}`)}
        style={{ fontSize: 13, color: done === active.length ? c.accent : c.dim }}>{done}/{active.length}</Txt>}
      {menu}
    </View>}
    {!compact && active.map(item => <View key={item.id} style={styles.row}><Pressable accessibilityRole="checkbox" accessibilityState={{ checked: checked(item.id), disabled: !check || item.id in pending }}
      disabled={!check || item.id in pending} onPress={async () => {
        if (!check) return;
        const value = !checked(item.id);
        setPending(prev => ({ ...prev, [item.id]: value }));
        try {
          await check(item.id, day, value);
        } finally {
          setPending(prev => { const next = { ...prev }; delete next[item.id]; return next; });
        }
      }} style={({ pressed }) => [styles.row, { opacity: pressed ? 0.65 : 1, minHeight: 44, flex: 1 }]}>
      <View style={[styles.center, { width: 23, height: 23, borderRadius: 7, borderWidth: 1, borderColor: checked(item.id) ? c.accent : c.dim,
        backgroundColor: checked(item.id) ? c.tint : c.paper }]}>
        {checked(item.id) && <Icon name="checkmark" color={c.accent} size={15} />}
      </View>
      <Txt muted={checked(item.id)} style={{ flex: 1, fontSize: 15 }}>{item.label}</Txt>
    </Pressable>{single && menu}</View>)}
    {!compact && active.length === 0 && <Txt muted style={styles.small}>{t('Brak czynności na dziś.', 'No steps for today.')}</Txt>}
    {source && <Pressable onPress={source.open} accessibilityRole="button"
      style={({ pressed }) => [styles.row, { minHeight: 44, gap: 7, opacity: pressed ? 0.65 : 1 }]}>
      <Icon name="book" color={source.color} size={14} />
      <Txt muted numberOfLines={1} style={[styles.grow, { fontSize: 13 }]}>{source.label}</Txt>
      <Icon name="chevron-forward" color={c.dim} size={13} />
    </Pressable>}
    {!compact && historyCollapsible && <Pressable accessibilityRole="button" accessibilityState={{ expanded: historyOpen }}
      onPress={() => setHistoryOpen(open => !open)}
      style={({ pressed }) => [styles.row, { minHeight: 44, gap: 7, opacity: pressed ? 0.65 : 1 }]}>
      <Icon name={historyOpen ? 'chevron-up' : 'chevron-down'} size={15} color={c.dim} />
      <Txt muted style={styles.small}>{t('Historia rutyny', 'Routine history')}</Txt>
    </Pressable>}
    {showHistory && <View style={{ borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line, paddingTop: 10, marginTop: 3, gap: 7 }}>
      <Txt muted numberOfLines={1} style={{ fontSize: 12 }}>{detail ? label(detail) : t('Ostatnie 16 tygodni', 'Last 16 weeks')}</Txt>
      <View style={{ flexDirection: 'row', gap: 3, maxWidth: 324 }}>
        {days.map(week => <View key={week[0].date} style={{ flex: 1, gap: 3 }}>
          {week.map(cell => cell.date > day
            ? <View key={cell.date} style={{ width: '100%', aspectRatio: 1 }} />
            : <Pressable key={cell.date} accessibilityRole="button" accessibilityLabel={label(cell)}
              onPress={() => inspect(cell.date === selected ? undefined : cell.date)}
              style={{ width: '100%', aspectRatio: 1, borderRadius: 3,
                backgroundColor: cell.done ? c.accent : c.wash,
                opacity: cell.done ? 0.24 + 0.76 * Math.min(1, cell.done / (cell.total || 1)) : 1,
                borderWidth: selected === cell.date || (!selected && cell.date === day) ? 1 : 0, borderColor: c.ink }} />)}
        </View>)}
      </View>
    </View>}
  </View>;
}

export function RoutineForm({ routine, save, remove, close }: {
  routine?: Routine;
  save: (title: string, items: RoutineItemEdit[]) => Promise<boolean>;
  remove?: () => Promise<boolean>;
  close: () => void;
}) {
  const { c, t } = useUI();
  const [title, setTitle] = useState(routine?.title ?? '');
  const index = useRef(0);
  const [items, setItems] = useState<(RoutineItemEdit & { key: string })[]>(
    routine?.items.filter(item => !item.archivedOn).map(item => ({ key: item.id, id: item.id, label: item.label })) ?? [],
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  async function submit() {
    setSaving(true);
    try {
      setError(false);
      if (await save(title, items.filter(item => item.label.trim()).map(({ id, label }) => ({ id, label })))) close();
    } catch {
      setError(true);
    } finally {
      setSaving(false);
    }
  }
  return <Sheet title={routine ? t('Edytuj rutynę', 'Edit routine') : t('Nowa rutyna', 'New routine')} close={close} footer={
    <View style={styles.row}>
      {remove && <Action icon="trash-outline" label={t('Usuń rutynę', 'Delete routine')} color={c.accent} disabled={saving}
        onPress={() => Alert.alert(t('Usunąć rutynę wraz z historią?', 'Delete routine and its history?'), undefined, [
          { text: t('Anuluj', 'Cancel'), style: 'cancel' },
          { text: t('Usuń', 'Delete'), style: 'destructive', onPress: async () => {
            setSaving(true);
            try { if (await remove()) close(); } finally { setSaving(false); }
          } },
        ])} />}
      <View style={styles.grow} />
      <Button solid label={t('Zapisz', 'Save')} disabled={!title.trim() || saving} onPress={submit} />
    </View>
  }>
    {error && <Txt style={{ color: c.accent }}>{t('Nie udało się zapisać rutyny.', 'Could not save routine.')}</Txt>}
    <Field autoFocus={!routine} value={title} onChangeText={setTitle} maxLength={100} placeholder={t('Np. Poranna rutyna', 'e.g. Morning routine')} />
    {items.map(item => <View key={item.key} style={styles.row}>
      <Field autoFocus={!item.id} style={styles.grow} value={item.label} maxLength={100} placeholder={t('Nazwa czynności', 'Item name')}
        onChangeText={label => setItems(prev => prev.map(row => row.key === item.key ? { ...row, label } : row))} />
      <Action icon="close" label={t('Usuń czynność', 'Remove item')} onPress={() => setItems(prev => prev.filter(row => row.key !== item.key))} />
    </View>)}
    {items.length < 24 && <Button icon="add-outline" quiet label={t('Dodaj czynność', 'Add an item')}
      onPress={() => { const key = String(index.current++); setItems(prev => [...prev, { key, label: '' }]); }} />}
    {!items.length && <Txt muted style={styles.small}>{t('Bez dodatkowych czynności odhaczasz całą rutynę.', 'Leave the list empty to check off the whole routine at once.')}</Txt>}
  </Sheet>;
}
