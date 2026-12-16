import { useState } from 'react';
import { View } from 'react-native';
import type { TableSource } from './formData';
import { matchRank } from './headingLinks';
import { kindIcons, TableValue, useSummaryLabels } from './NoteTable';
import { maxLabel, normalizeInput, summaries, supportsSummary } from './tableData';
import { operators, queryResult, querySizes, type Filter, type Operator, type TableQuery } from './tableQuery';
import { Action, Button, Field, Row, Sheet, Txt, styles, useUI } from './ui';

export function QueryPicker({ sources, initial, apply, close }: {
  sources: TableSource[]; initial?: TableQuery; apply: (q: TableQuery) => void; close: () => void;
}) {
  const { c, language, t } = useUI();
  const labels = useSummaryLabels();
  const [query, setQuery] = useState(initial);
  const [search, setSearch] = useState<string>();
  const [adding, setAdding] = useState(false);
  const [open, setOpen] = useState<string>();
  const source = sources.find(s => s.media.id === query?.table);
  const title = t('Dane z tabeli', 'Table data');
  const note = (s: TableSource) => s.local ? t('Ta notatka', 'This note') : s.noteTitle || t('Bez tytułu', 'Untitled');

  if (!query || !source || search !== undefined) {
    const matches = search === undefined ? sources.slice(0, 4) : sources.filter(s =>
      matchRank([s.media.title, note(s), ...s.table.columns.map(c => c.title)].join(' '), search) !== undefined);
    const choose = (s: TableSource) => {
      if (s !== source) {
        const numeric = s.table.columns.find(c => supportsSummary(c.kind));
        setQuery({ table: s.media.id, column: numeric?.id ?? '', summary: numeric ? 'sum' : 'count', filters: [],
          prefix: query?.prefix ?? '', suffix: query?.suffix ?? '', size: query?.size ?? 'normal', highlight: query?.highlight ?? true });
      }
      setSearch(undefined);
      setAdding(false);
      setOpen(undefined);
    };
    return <Sheet title={search === undefined ? title : t('Wszystkie tabele', 'All tables')} close={close}
      back={search !== undefined ? () => setSearch(undefined) : undefined}>
      {search !== undefined
        ? <Field autoFocus placeholder={t('Szukaj tabel, notatek lub kolumn…', 'Search tables, notes or columns…')} value={search} onChangeText={setSearch} />
        : <Txt muted>{!sources.length ? t('W tym notatniku nie ma jeszcze tabel.', 'There are no tables in this notebook yet.')
          : query ? t('Tabela jest niedostępna. Wybierz inną.', 'The source is unavailable. Choose another table.') : t('Z której tabeli?', 'Which table?')}</Txt>}
      {matches.map(s => <Row key={s.media.id} icon="grid-outline" label={s.media.title}
        detail={[note(s), ...s.table.columns.map(c => c.title)].join(' · ')} onPress={() => choose(s)} />)}
      {search !== undefined && !matches.length && <Txt muted>{t('Brak pasujących tabel', 'No matching tables')}</Txt>}
      {sources.length > 0 && search === undefined && <Button icon="search" label={t('Szukaj w całym notatniku', 'Search entire notebook')} onPress={() => setSearch('')} />}
    </Sheet>;
  }

  const { table } = source;
  const numeric = table.columns.filter(c => supportsSummary(c.kind));
  const update = (patch: Partial<TableQuery>) => setQuery({ ...query, ...patch });
  const change = (i: number, patch: Partial<Filter>) => update({ filters: query.filters.map((f, index) => index === i ? { ...f, ...patch } : f) });
  const prepared = { ...query, prefix: query.prefix.trim(), suffix: query.suffix.trim(), filters: query.filters.map(f => ({
    ...f, value: ['empty', 'filled'].includes(f.op) ? '' : normalizeInput(f.kind, f.value),
    end: f.op === 'between' ? normalizeInput(f.kind, f.end) : '',
  })) };
  const result = queryResult(prepared, table, language);
  const names: Record<Operator, string> = {
    is: t('To', 'Is'), is_not: t('To nie', 'Is not'), contains: t('Zawiera', 'Contains'),
    from: t('Od', 'From'), until: t('Do', 'Through'), between: t('Od … do …', 'Between'),
    empty: t('Puste', 'Empty'), filled: t('Niepuste', 'Not empty'),
  };
  const wrap = { flexWrap: 'wrap' as const, gap: 4 };
  return <Sheet title={title} close={close} footer={<View style={styles.row}>
    <View style={styles.grow}>
      {result ? <>
        <Txt numberOfLines={2} style={{ fontSize: querySizes[query.size], fontWeight: '700', alignSelf: 'flex-start',
          color: query.highlight ? c.accent : c.ink, backgroundColor: query.highlight ? c.tint : undefined }}>{result.label}</Txt>
        <Txt muted style={styles.small}>{t('Wiersze', 'Rows')} · {result.count} / {table.rows.length}</Txt>
      </> : <Txt muted>{t('Sprawdź kolumnę, wartości i kolejność zakresu.', 'Check the column, values and range order.')}</Txt>}
    </View>
    <Button solid disabled={!result} label={initial ? t('Zapisz', 'Save') : t('Wstaw', 'Insert')} onPress={() => apply(prepared)} />
  </View>}>
    <Row icon="grid-outline" label={source.media.title} detail={note(source)} onPress={() => setSearch('')} />
    <View style={[styles.row, wrap]}>
      {summaries.filter(s => s === 'count' || numeric.length).map(s => <Button key={s} active={s === query.summary}
        label={s === 'count' ? t('Liczba wierszy', 'Row count') : labels[s]} onPress={() => update({ summary: s })} />)}
    </View>
    {query.summary !== 'count' && <View style={[styles.row, wrap]}>
      {numeric.map(col => <Button key={col.id} quiet active={col.id === query.column} icon={kindIcons[col.kind]} label={col.title}
        onPress={() => update({ column: col.id })} />)}
    </View>}
    {query.filters.map((filter, i) => {
      const col = table.columns.find(c => c.id === filter.column && c.kind === filter.kind);
      return <View key={i} style={{ borderColor: c.line, borderWidth: 1, borderRadius: 14, padding: 10, gap: 6 }}>
        <View style={styles.row}>
          <Txt style={[styles.grow, { fontWeight: '600' }]}>{col?.title ?? t('Brak kolumny', 'Missing column')}</Txt>
          <Action icon="close" label={t('Usuń warunek', 'Remove filter')} onPress={() => {
            setOpen(undefined); update({ filters: query.filters.filter((_, n) => n !== i) });
          }} />
        </View>
        <View style={[styles.row, wrap]}>
          {operators(filter.kind).map(op => <Button key={op} active={filter.op === op}
            label={filter.kind !== 'checkbox' ? names[op] : op === 'filled' ? t('Zaznaczone', 'Checked') : t('Niezaznaczone', 'Unchecked')}
            onPress={() => { setOpen(undefined); change(i, { op }); }} />)}
        </View>
        {col && !['empty', 'filled'].includes(filter.op) && (['value', 'end'] as const).map(key => {
          if (key === 'end' && filter.op !== 'between') return null;
          const id = i + key;
          return <View key={id}>
            {filter.op === 'between' && <Txt muted style={styles.small}>{key === 'value' ? names.from : names.until}</Txt>}
            <TableValue form column={col} value={filter[key]} open={open === id} toggle={() => setOpen(open === id ? undefined : id)}
              change={v => change(i, { [key]: v })} />
          </View>;
        })}
      </View>;
    })}
    {query.filters.length < 8 && <Button icon={adding ? 'chevron-up' : 'add'} label={t('Dodaj warunek', 'Add filter')}
      onPress={() => { setOpen(undefined); setAdding(!adding); }} />}
    {adding && table.columns.map(col => <Row key={col.id} icon={kindIcons[col.kind]} label={col.title} onPress={() => {
      update({ filters: [...query.filters, { column: col.id, kind: col.kind, op: operators(col.kind)[0], value: '', end: '' }] });
      setAdding(false);
    }} />)}
    <View style={styles.row}>
      <Field style={styles.grow} maxLength={maxLabel} value={query.prefix} placeholder={t('Opis (opcjonalnie)', 'Label (optional)')} onChangeText={prefix => update({ prefix })} />
      <Field style={{ width: 90 }} maxLength={maxLabel} value={query.suffix} placeholder={t('np. zł', 'e.g. USD')} onChangeText={suffix => update({ suffix })} />
    </View>
    <View style={[styles.row, wrap]}>
      {(['small', 'normal', 'large'] as const).map((size, i) => <Button key={size} active={query.size === size}
        label={[t('Mały', 'Small'), t('Średni', 'Medium'), t('Duży', 'Large')][i]} onPress={() => update({ size })} />)}
      <Action icon="color-fill-outline" label={t('Wyróżnienie', 'Highlight')} active={query.highlight} onPress={() => update({ highlight: !query.highlight })} />
    </View>
  </Sheet>;
}
