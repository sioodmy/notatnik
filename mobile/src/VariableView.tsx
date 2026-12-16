import MaterialCommunityIcons from '@expo/vector-icons/MaterialCommunityIcons';
import { useMemo, useState } from 'react';
import { FlatList, Pressable, StyleSheet, Text, View } from 'react-native';
import { advance, today } from './dates';
import { Action, Button, Field, Icon, Layer, Sheet, Txt, noteTypeface, styles, useBack, useUI } from './ui';
import { VariableChart } from './VariableChart';
import { valueLabel, variableNameLabel, variableOperationLabel, type VariableBook, type VariableChange, type VariableChip, type VariableProblem } from './variables';

export const variableChipText = { fontSize: 14, includeFontPadding: false, ...noteTypeface('500') };
export const variableChipValue = { ...noteTypeface('700') };
export const variableChipOperation = { fontSize: 12.5, includeFontPadding: false, ...noteTypeface('600') };
export const variableChipArrow = { fontSize: 13, includeFontPadding: false, ...noteTypeface('500') };
export const variableChipHeight = 26;
const chipPadding = 10;
const chipGap = 7;
const brainSize = 15;

export function variableChipContent(chip: VariableChip) {
  return {
    result: chip.value != null ? valueLabel(chip.value) : chip.problem === 'undefined' ? '…' : '!',
    name: variableNameLabel(chip),
    operation: chip.occurrences?.length ? undefined : variableOperationLabel(chip),
  };
}

export function variableChipExtraWidth(chip: VariableChip) {
  return chipPadding * 2 + brainSize + chipGap * (variableChipContent(chip).operation ? 4 : 2);
}

export function InlineVariable({ chip, open, selected, inline, width, height }: {
  chip: VariableChip; selected?: boolean; open?: (names: string[]) => void; inline?: boolean; width?: number; height?: number;
}) {
  const { c, t } = useUI();
  const { name, result, operation } = variableChipContent(chip);
  const color = selected ? c.onButton : c.accent;
  const backgroundColor = selected ? c.button : c.tint;
  const badgeBackground = selected ? `${c.onButton}2e` : `${c.accent}22`;
  const hint = t('Pokaż historię zmiennych', 'Show variable history');
  const label = operation ? `${name}, ${operation} → ${result}` : `${name}, ${result}`;
  const onPress = open ? () => open(chip.groupNames?.length ? chip.groupNames : chip.names) : undefined;
  const brain = <MaterialCommunityIcons name="brain" size={brainSize} color={color} accessible={false} allowFontScaling={false} />;
  if (chip.occurrences?.length) {
    let cursor = 0;
    return <Text style={[variableChipText, { color, backgroundColor }]}>
      {'\u00a0\u00a0'}{brain}{'\u00a0\u00a0'}
      {chip.occurrences.map(({ start, end, name }) => {
        const prefix = chip.source.slice(cursor, start);
        cursor = end;
        return <Text key={start}>{prefix}<Text
          accessibilityRole={open ? 'button' : undefined} accessibilityHint={open ? hint : undefined}
          style={{ textDecorationLine: 'underline' }}
          onPress={open ? event => { event.stopPropagation(); open([name]); } : undefined}>
          {chip.source.slice(start, end)}
        </Text></Text>;
      })}
      {chip.source.slice(cursor)}{'\u00a0\u00a0'}
      <Text accessibilityRole={open ? 'button' : undefined} accessibilityHint={open ? hint : undefined}
        onPress={onPress ? event => { event.stopPropagation(); onPress(); } : undefined}
        style={variableChipValue}>{result}</Text>{'\u00a0\u00a0'}
    </Text>;
  }
  if (inline && !width) return (
    <Text accessibilityLabel={label} accessibilityRole={open ? 'button' : undefined} accessibilityHint={open ? hint : undefined}
      onPress={onPress ? event => { event.stopPropagation(); onPress(); } : undefined}
      style={[variableChipText, { color, backgroundColor }]}>
      {'\u00a0\u00a0'}{brain}{'\u00a0\u00a0'}{name}
      {operation && <>{'\u00a0'}<Text style={[variableChipOperation, { color, backgroundColor: badgeBackground }]}>{operation}</Text>{'\u00a0→'}</>}
      {'\u00a0\u00a0'}<Text style={variableChipValue}>{result}</Text>{'\u00a0\u00a0'}
    </Text>
  );
  return <Pressable accessibilityLabel={label} accessibilityRole={open ? 'button' : undefined} accessibilityHint={open ? hint : undefined}
    onPress={onPress ? event => { event.stopPropagation(); onPress(); } : undefined}
    style={[styles.row, {
      minHeight: variableChipHeight, height, width, marginHorizontal: 1, paddingHorizontal: chipPadding,
      paddingVertical: 3, gap: chipGap, borderRadius: 8, backgroundColor,
    }]}>
    {brain}
    <Text numberOfLines={1} style={[variableChipText, { color, flexShrink: 1 }]}>{name}</Text>
    {operation && <>
      <View style={{ borderRadius: 5, paddingHorizontal: 5, paddingVertical: 1, backgroundColor: badgeBackground }}>
        <Text numberOfLines={1} style={[variableChipOperation, { color }]}>{operation}</Text>
      </View>
      <Text numberOfLines={1} style={[variableChipArrow, { color, opacity: 0.65 }]}>→</Text>
    </>}
    <Text numberOfLines={1} style={[variableChipText, variableChipValue, { color, maxWidth: '65%' }]}>{result}</Text>
  </Pressable>;
}

export function variableProblem(problem: VariableProblem | null | undefined, t: ReturnType<typeof useUI>['t']) {
  switch (problem) {
    case 'undefined': return t('Brak wartości', 'No value yet');
    case 'numberRequired': return t('Ta operacja wymaga liczb', 'This operation needs numbers');
    case 'divisionByZero': return t('Dzielenie przez zero', 'Division by zero');
    case 'overflow': return t('Wynik poza zakresem', 'Result out of range');
  }
}

type HistoryRow = { name: string; color: string; entry: VariableChange };
const previewLimit = 6;

export function VariableHistory({ view, names, jump, close }: {
  view?: VariableBook; names: string[]; jump: (change: VariableChange) => void; close: () => void;
}) {
  const { c, t, language, dark } = useUI();
  const [full, setFull] = useState(false);
  const [filter, setFilter] = useState<string>();
  const [months, setMonths] = useState(0);
  const [oldest, setOldest] = useState(false);
  const [query, setQuery] = useState('');
  useBack(full ? close : undefined);
  const title = names.length === 1 ? t('Historia zmiennej', 'Variable history') : t('Historia zmiennych', 'Variable history');
  const date = useMemo(() => new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }), [language]);
  const todayIso = today();
  const [plotEnd] = useState(Date.now);
  const cutoff = full && months ? new Date(`${advance(todayIso, { every: months, unit: 'm' }, -1)}T00:00:00`).getTime() : 0;
  const series = useMemo(() => {
    const colors = dark
      ? [c.accent, '#54d9ba', '#ffb471', '#e9a5ff', '#ff87a8', '#a2c8d8']
      : [c.accent, '#008773', '#b65c19', '#9b54b8', '#c54373', '#486573'];
    return names.map((name, i) => ({
      name, color: colors[i % colors.length],
      entries: Object.hasOwn(view?.history ?? {}, name) ? view!.history[name] : [],
      value: Object.hasOwn(view?.values ?? {}, name) ? view!.values[name] : undefined,
    }));
  }, [c.accent, dark, names, view]);
  const visible = useMemo(() => series.filter(line => !filter || line.name === filter), [series, filter]);
  const rows = useMemo(() => {
    const terms = full ? query.trim().toLocaleLowerCase(language).split(/\s+/).filter(Boolean) : [];
    const items = visible.flatMap(({ name, color, entries }) => entries.flatMap(entry => {
      if (entry.modified < cutoff) return [];
      if (terms.length) {
        const text = [name, entry.title, entry.before, entry.context, entry.after, entry.chip.value, entry.previous,
          date.format(entry.modified), today(new Date(entry.modified))].join(' ').toLocaleLowerCase(language);
        if (!terms.every(term => text.includes(term))) return [];
      }
      return [{ name, color, entry }];
    }));
    items.sort(({ entry: a }, { entry: b }) => a.modified - b.modified
      || (a.noteId < b.noteId ? -1 : a.noteId > b.noteId ? 1 : 0) || a.line - b.line || a.chip.start - b.chip.start);
    return full && oldest ? items : items.reverse();
  }, [visible, cutoff, full, query, oldest, language, date]);
  const toggleFull = () => {
    setFull(!full);
  };
  const filterPill = (name?: string, value?: string | number, color?: string) => {
    const selected = name === filter;
    const label = name ?? t('Wszystkie', 'All');
    const style = [styles.row, { borderRadius: 18, backgroundColor: series.length > 1 && selected ? c.tint : c.wash, paddingHorizontal: 11,
      minHeight: 34, gap: 7, maxWidth: '100%' as const }];
    const content = <>
      {color && <View style={{ width: 7, height: 7, borderRadius: 4, backgroundColor: color }} />}
      <Txt numberOfLines={1} style={{ maxWidth: 150, flexShrink: 1, color: selected ? c.accent : c.ink }}>{label}</Txt>
      {value !== undefined && <Txt numberOfLines={1} style={{ maxWidth: 108, flexShrink: 1, fontWeight: '700' }}>{valueLabel(value)}</Txt>}
    </>;
    return series.length > 1 ? <Pressable key={name ?? ''} style={style}
      accessibilityRole="button" accessibilityState={{ selected }} onPress={() => setFilter(selected ? undefined : name)}>
      {content}
    </Pressable> : <View key={name} style={style}>{content}</View>;
  };
  const legend = <View style={[styles.row, { flexWrap: 'wrap', gap: 7 }]}>
    {series.length > 1 && filterPill()}
    {series.map(item => filterPill(item.name, item.value, item.color))}
  </View>;
  const empty = <Txt muted style={{ paddingVertical: 18 }}>
    {query.trim() || cutoff ? t('Brak wyników', 'No results') : t('Nie ma jeszcze zmian', 'No changes yet')}
  </Txt>;
  const renderRow = ({ name, color, entry }: HistoryRow) => {
    const problem = variableProblem(entry.chip.problem, t);
    const result = problem ?? [
      entry.previous == null ? undefined : valueLabel(entry.previous),
      entry.chip.value == null ? undefined : valueLabel(entry.chip.value),
    ].filter(part => part !== undefined).join(' → ');
    return <Pressable accessibilityRole="button" onPress={() => jump(entry)}
      style={({ pressed }) => [styles.row, {
        paddingVertical: 10, gap: 9, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line,
        backgroundColor: pressed ? c.wash : undefined,
      }]}>
      <View style={[styles.grow, { gap: 4 }]}>
        <View style={[styles.row, { gap: 7 }]}>
          {series.length > 1 && <>
            <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: color }} />
            <Txt numberOfLines={1} style={[styles.small, { color, maxWidth: '45%' }]}>{name}</Txt>
          </>}
          <Txt numberOfLines={1} style={{ fontWeight: '700', flexShrink: 1 }}>{result}</Txt>
        </View>
        <Txt muted numberOfLines={1} style={styles.small}>{entry.title || t('Bez tytułu', 'Untitled')} · {entry.line + 1}</Txt>
        <Txt muted numberOfLines={1} style={styles.small}>{entry.before}{entry.context}{entry.after}</Txt>
      </View>
      <Txt muted style={styles.small}>{date.format(entry.modified)}</Txt>
      <Icon name="chevron-forward" color={c.dim} size={13} />
    </Pressable>;
  };
  const rowKey = ({ name, entry }: HistoryRow) => JSON.stringify([name, entry.noteId, entry.line, entry.chip.start]);
  const hasNumbers = series.some(item => item.entries.some(entry => typeof entry.chip.value === 'number'));
  if (!full) return <Sheet title={title} close={close}
    actions={<Action icon="expand-outline" label={t('Pełne okno', 'Full window')} onPress={toggleFull} />}>
    {legend}
    {rows.length ? rows.slice(0, previewLimit).map(row => <View key={rowKey(row)}>{renderRow(row)}</View>) : empty}
    {(rows.length > previewLimit || hasNumbers) && <Button active onPress={toggleFull}
      label={hasNumbers ? t('Wykres i cała historia', 'Chart and full history') : t('Pokaż całą historię', 'View full history')} />}
  </Sheet>;

  const periods = [[1, t('1 mies.', '1M')], [3, t('3 mies.', '3M')], [12, t('1 rok', '1Y')], [0, t('Całość', 'All time')]] as const;
  return <Layer keyboard>
    <View style={[styles.row, { paddingHorizontal: 16, minHeight: 50, gap: 2, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: c.line }]}>
      <Txt numberOfLines={1} style={[styles.heading, styles.grow, { fontSize: 21 }]}>{title}</Txt>
      <Action icon="contract-outline" label={t('Podgląd', 'Compact view')} onPress={toggleFull} />
      <Action icon="close" label={t('Zamknij', 'Close')} onPress={close} />
    </View>
    <FlatList data={rows} keyExtractor={rowKey} renderItem={({ item }) => renderRow(item)}
      style={styles.grow} contentContainerStyle={{ width: '100%', maxWidth: 850, alignSelf: 'center', paddingHorizontal: 18, paddingBottom: 12 }}
      keyboardShouldPersistTaps="handled" keyboardDismissMode="on-drag"
      ListEmptyComponent={empty}
      ListHeaderComponent={<View style={{ gap: 12, paddingVertical: 12 }}>
        {legend}
        <View style={[styles.row, { gap: 6 }]}>
          <Field style={styles.grow} value={query} onChangeText={setQuery} autoCorrect={false} returnKeyType="search"
            accessibilityLabel={t('Szukaj w historii', 'Search history')} placeholder={t('Szukaj w historii…', 'Search history…')} />
          <Action icon={oldest ? 'arrow-up' : 'arrow-down'} label={oldest ? t('Najstarsze najpierw', 'Oldest first') : t('Najnowsze najpierw', 'Newest first')}
            onPress={() => setOldest(!oldest)} style={{ backgroundColor: c.wash }} />
        </View>
        <View style={[styles.row, { flexWrap: 'wrap', gap: 6 }]}>
          {periods.map(([period, label]) => <Pressable key={period} accessibilityRole="button"
            accessibilityState={{ selected: months === period }} onPress={() => setMonths(period)}
            style={{ borderRadius: 10, paddingHorizontal: 10, paddingVertical: 8, backgroundColor: months === period ? c.tint : c.wash }}>
            <Txt style={[styles.small, { color: months === period ? c.accent : c.dim }]}>{label}</Txt>
          </Pressable>)}
        </View>
        <VariableChart series={visible} cutoff={cutoff} now={plotEnd} />
      </View>}
    />
  </Layer>;
}
