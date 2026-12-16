import { randomUUID } from 'expo-crypto';
import { useMemo, useState } from 'react';
import { Alert, Pressable, ScrollView, StyleSheet, View } from 'react-native';
import { Grid } from './Calendar';
import { formatDate, today } from './dates';
import { matchRank } from './headingLinks';
import type { Media } from './model';
import {
  cellValue, columnKinds, hasOptions, maxCell, maxColumns, maxLabel, maxOptions, maxRows,
  readTable, removeColumn, setCell, validLabel, type Column, type ColumnKind, type Table,
} from './tableData';
import { Action, Button, Field, Icon, Sheet, Txt, styles, useUI, type IconName } from './ui';

export type TableEdit = { kind: 'title' } | { kind: 'column'; column?: string };
export type TableChange = (apply: (table: Table) => Table, title?: string) => boolean;
const previewRows = 6;
const pageSize = 18;
const divider = StyleSheet.hairlineWidth;
export const kindIcons: Record<ColumnKind, IconName> = {
  text: 'text-outline',
  select: 'list-outline',
  status: 'radio-button-on-outline',
  date: 'calendar-clear-outline',
  checkbox: 'checkbox-outline',
  rating: 'star-half-outline',
};

function useLabels() {
  const { t } = useUI();
  return {
    text: t('Tekst', 'Text'),
    select: t('Wybór', 'Select'),
    status: t('Status', 'Status'),
    date: t('Data', 'Date'),
    checkbox: t('Pole wyboru', 'Checkbox'),
    rating: t('Ocena', 'Rating'),
  };
}

function ChoiceLabel({ value, column }: { value: string; column: Column }) {
  const { c } = useUI();
  const index = column.options?.indexOf(value) ?? -1;
  const color = [c.dim, '#b27922', '#398364', '#6577ba'][Math.max(0, index) % 4];
  return <View style={[styles.row, { alignSelf: 'flex-start', maxWidth: '100%', gap: 5, paddingHorizontal: 8,
    paddingVertical: 3, borderRadius: 6, backgroundColor: color + '21' }]}>
    {column.kind === 'status' && <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: color }} />}
    <Txt numberOfLines={1} style={{ fontSize: 13, flexShrink: 1 }}>{value}</Txt>
  </View>;
}

function Stars({ value, change, label }: { value: string; change?: (value: string) => void; label: string }) {
  const { c, language } = useUI();
  const rating = Number(value);
  return <View style={styles.row} accessible accessibilityRole={change ? 'adjustable' : undefined}
    accessibilityLabel={label} accessibilityValue={{ min: 0, max: 5, now: rating }}
    accessibilityActions={change ? [{ name: 'increment' }, { name: 'decrement' }] : undefined}
    onAccessibilityAction={event => {
      const next = Math.max(0, Math.min(5, rating + (event.nativeEvent.actionName === 'increment' ? 0.5 : -0.5)));
      change?.(next ? String(next) : '');
    }}>
    {[1, 2, 3, 4, 5].map(star => <View key={star} style={[styles.center, { width: change ? 34 : 19, minHeight: change ? 44 : 24 }]}>
      <Icon name={rating >= star ? 'star' : rating > star - 1 ? 'star-half-outline' : 'star-outline'}
        size={change ? 24 : 16} color={rating > star - 1 ? '#b77b22' : c.dim} />
      {change && <View style={[StyleSheet.absoluteFill, styles.row]}>
        {[star - 0.5, star].map(next => <Pressable key={next} style={{ flex: 1, height: '100%' }}
          accessibilityRole="button" accessible={false}
          onPress={() => change(next === rating ? '' : String(next))} />)}
      </View>}
    </View>)}
    {change && <Txt muted style={{ fontSize: 12, marginLeft: 3 }}>
      {value ? rating.toLocaleString(language) : '—'}
    </Txt>}
  </View>;
}

function InlineCalendar({ value, choose }: { value: string; choose: (value: string) => void }) {
  const { t } = useUI();
  const [month, setMonth] = useState(value || today());
  return <>
    <Grid selected={value} visibleDay={month} browse={setMonth} choose={choose} />
    <View style={[styles.row, { justifyContent: 'space-between' }]}>
      <Button quiet label={t('Dziś', 'Today')} onPress={() => choose(today())} />
      {!!value && <Button quiet label={t('Wyczyść', 'Clear')} onPress={() => choose('')} />}
    </View>
  </>;
}

export function TableValue({ column, value, change, open, toggle, form, label = column.title }: {
  column: Column; value: string; change?: (value: string) => void;
  open?: boolean; toggle?: () => void; form?: boolean; label?: string;
}) {
  const { c, t, language } = useUI();
  const pick = (next: string) => { change?.(next); if (open) toggle?.(); };
  const dropdown = hasOptions(column.kind) || column.kind === 'date';
  const display = value && column.kind === 'date' ? formatDate(value, language, { dateStyle: 'medium' }) : value;
  if (column.kind === 'rating') return <Stars value={value} change={change} label={label} />;
  if (column.kind === 'text' && form) return <Field value={value} onChangeText={change} editable={!!change}
    placeholder={t('Wpisz odpowiedź', 'Enter a response')} accessibilityLabel={label} maxLength={maxCell} />;
  if (column.kind === 'checkbox') return <Pressable disabled={!change} onPress={() => change?.(value ? '' : 'true')}
    accessibilityLabel={label} accessibilityRole="checkbox" accessibilityState={{ checked: !!value, disabled: !change }}
    style={[styles.row, { gap: 8, minHeight: 44 }]}>
    <Icon name={value ? 'checkbox-outline' : 'square-outline'} size={19} color={value ? c.accent : c.dim} />
    {form && <Txt muted={!value}>{value ? t('Tak', 'Yes') : t('Zaznacz', 'Check')}</Txt>}
  </Pressable>;
  const content = hasOptions(column.kind) && value ? <ChoiceLabel value={value} column={column} />
    : <Txt muted={!value} numberOfLines={1} style={{ flexShrink: 1, fontSize: form ? 15 : 14 }}>
      {display || (form ? column.kind === 'date' ? t('Wybierz datę', 'Choose a date') : t('Wybierz opcję', 'Choose an option') : '—')}
    </Txt>;
  return <View>
    <Pressable disabled={!toggle} onPress={toggle} accessibilityRole={toggle ? 'button' : undefined}
      accessibilityLabel={`${label}, ${display || t('puste', 'empty')}`}
      accessibilityState={dropdown && toggle ? { expanded: !!open } : undefined}
      style={[styles.row, { minHeight: 44, gap: 6, justifyContent: 'space-between' },
        form && { paddingHorizontal: 12, borderRadius: 10, backgroundColor: c.wash }]}>
      {content}
      {dropdown && toggle && <Icon name={open ? 'chevron-up' : column.kind === 'date' ? 'calendar-outline' : 'chevron-down'} size={14} color={c.dim} />}
    </Pressable>
    {open && dropdown && <View style={{ marginBottom: 8, padding: 6, borderWidth: divider, borderColor: c.line, borderRadius: 10, backgroundColor: c.sheet }}>
      {column.kind === 'date' ? <InlineCalendar value={value} choose={pick} /> : <>
        <ScrollView nestedScrollEnabled keyboardShouldPersistTaps="handled" style={{ maxHeight: 240, flexGrow: 0 }}>
        {column.options?.map(option => <Pressable key={option} accessibilityRole="button"
          accessibilityState={{ selected: option === value }} onPress={() => pick(option)}
          style={[styles.row, { minHeight: 40, paddingHorizontal: 4, gap: 4, justifyContent: 'space-between',
            borderRadius: 7, backgroundColor: option === value ? c.wash : undefined }]}>
          <ChoiceLabel value={option} column={column} />
          {option === value && <Icon name="checkmark" size={14} color={c.accent} />}
        </Pressable>)}
        {!column.options?.length && <Txt muted style={{ padding: 6 }}>{t('Brak opcji', 'No options')}</Txt>}
        </ScrollView>
        {!!value && <Button quiet label={t('Wyczyść', 'Clear')} onPress={() => pick('')} />}
      </>}
    </View>}
  </View>;
}

export function NoteTable({ media, compact, expanded, open, edit, update, remove }: {
  media: Media; compact?: boolean; expanded?: boolean; open?: () => void;
  edit?: (edit: TableEdit) => void; update?: TableChange; remove?: () => void;
}) {
  const { c, t } = useUI();
  const table = useMemo(() => readTable(media.text), [media.text]);
  const [active, setActive] = useState<{ row: string; column: string }>();
  const [page, setPage] = useState(0);
  const [filter, setFilter] = useState('');
  const [width, setWidth] = useState(0);
  if (!table) return <Txt muted>{media.title}</Txt>;
  const query = filter.trim();
  const matching = query ? table.rows.filter(row => Object.values(row.cells).some(value => matchRank(value, query) !== undefined)) : table.rows;
  const last = Math.max(0, Math.ceil(matching.length / pageSize) - 1);
  const current = Math.min(page, last);
  const rows = expanded ? matching.slice(current * pageSize, (current + 1) * pageSize) : table.rows.slice(compact ? -2 : -previewRows);
  const cellStyle = (column?: Column) => ({
    width: column ? Math.max(column.kind === 'date' ? 292 : column.kind === 'rating' ? 220 : 148,
      Math.floor((width - (update ? 36 : 0)) / table.columns.length)) : 36,
    minHeight: 44, paddingHorizontal: column ? 9 : 0, justifyContent: 'flex-start' as const,
    borderRightWidth: divider, borderBottomWidth: divider, borderColor: c.line,
  });
  const count = t(`${table.rows.length} wierszy`, `${table.rows.length} rows`);
  const addRow = () => {
    const id = randomUUID();
    if (update?.(latest => latest.rows.length < maxRows ? { ...latest, rows: [...latest.rows, { id, cells: {} }] } : latest)) {
      setFilter('');
      setPage(Math.floor(table.rows.length / pageSize));
      const firstText = table.columns.find(column => column.kind === 'text');
      if (firstText) setActive({ row: id, column: firstText.id });
    }
  };
  return <View onLayout={event => setWidth(event.nativeEvent.layout.width)}
    style={[expanded && styles.grow, { borderWidth: divider, borderRadius: expanded ? 16 : 12, borderColor: c.line, overflow: 'hidden', backgroundColor: c.paper }]}>
    <View style={[styles.row, { paddingLeft: 12, gap: 3, borderBottomWidth: divider, borderColor: c.line }]}>
      <Pressable disabled={!edit && !open} onPress={edit ? () => edit({ kind: 'title' }) : open}
        accessibilityRole={edit || open ? 'button' : undefined} style={[styles.row, styles.grow, { minHeight: 46, gap: 8 }]}>
        <Icon name="grid-outline" size={17} color={c.accent} />
        <View style={styles.grow}>
          <Txt numberOfLines={1} style={{ fontWeight: '700', fontSize: 15 }}>{media.title}</Txt>
          <Txt muted style={{ fontSize: 11 }}>{count}</Txt>
        </View>
      </Pressable>
      {edit && table.columns.length < maxColumns && <Action icon="add-outline" label={t('Dodaj kolumnę', 'Add column')}
        onPress={() => edit({ kind: 'column' })} size={19} color={c.dim} />}
      {open && !compact && !expanded && <Action icon="expand-outline" label={t('Otwórz pełną tabelę', 'Open full table')} onPress={open} size={17} color={c.dim} />}
      {remove && <Action icon="trash-outline" label={t('Usuń tabelę', 'Delete table')} onPress={remove} size={16} color={c.dim} />}
    </View>
    {expanded && <Field value={filter} onChangeText={value => { setFilter(value); setPage(0); setActive(undefined); }}
      accessibilityLabel={t('Szukaj w tabeli', 'Search table')} placeholder={t('Szukaj w tabeli…', 'Search table…')}
      style={{ margin: 10, minHeight: 42, paddingVertical: 8, fontSize: 14 }} />}
    <ScrollView horizontal nestedScrollEnabled keyboardShouldPersistTaps="handled" style={!expanded && { flexGrow: 0 }}>
      <View>
        <View style={{ flexDirection: 'row', backgroundColor: c.wash }}>
          {table.columns.map(column => <Pressable key={column.id} disabled={!edit}
            onPress={() => edit?.({ kind: 'column', column: column.id })} accessibilityLabel={column.title}
            style={[cellStyle(column), { justifyContent: 'center' }]}>
            <View style={[styles.row, { gap: 6 }]}>
              <Icon name={kindIcons[column.kind]} size={14} color={c.dim} />
              <Txt muted numberOfLines={1} style={{ fontSize: 13, flexShrink: 1 }}>{column.title}</Txt>
            </View>
          </Pressable>)}
          {!!update && <View style={cellStyle()} />}
        </View>
        <ScrollView scrollEnabled={!!expanded} nestedScrollEnabled keyboardShouldPersistTaps="handled" style={!expanded && { flexGrow: 0 }}>
          {rows.map(item => <View key={item.id} style={{ flexDirection: 'row' }}>
            {table.columns.map(column => {
              const value = cellValue(item, column.id);
              const editing = active?.row === item.id && active.column === column.id;
              const change = update ? (next: string) => update(latest => setCell(latest, item.id, column.id, next)) : undefined;
              return <View key={column.id} style={[cellStyle(column), editing && { backgroundColor: c.wash }]}>
                {editing && column.kind === 'text' && change
                  ? <Field autoFocus defaultValue={value} maxLength={maxCell} selectTextOnFocus
                      accessibilityLabel={column.title} returnKeyType="done"
                      style={{ minHeight: 43, paddingHorizontal: 0, paddingVertical: 4, fontSize: 14, backgroundColor: 'transparent' }}
                      onEndEditing={event => { change(event.nativeEvent.text); setActive(current => current?.row === item.id && current.column === column.id ? undefined : current); }} />
                  : <TableValue column={column} value={value} change={change} open={editing}
                    toggle={update ? () => setActive(editing ? undefined : { row: item.id, column: column.id }) : undefined} />}
              </View>;
            })}
            {update && <View style={cellStyle()}>
              <Action icon="close" label={t('Usuń wiersz', 'Delete row')} color={c.dim} size={14} style={{ width: 36 }}
                onPress={() => Alert.alert(t('Usunąć wiersz?', 'Delete row?'), undefined, [
                  { text: t('Anuluj', 'Cancel'), style: 'cancel' },
                  { text: t('Usuń', 'Delete'), style: 'destructive', onPress: () => update(latest => ({
                    ...latest, rows: latest.rows.filter(row => row.id !== item.id),
                  })) },
                ])} />
            </View>}
          </View>)}
        </ScrollView>
      </View>
    </ScrollView>
    {!rows.length && <Txt muted style={{ margin: 12 }}>{query ? t('Brak wyników', 'No matches') : t('Brak wierszy', 'No rows yet')}</Txt>}
    {!compact && (update || last > 0) && <View style={[styles.row, { paddingHorizontal: 6, minHeight: 44, borderTopWidth: divider, borderColor: c.line }]}>
      {update && table.rows.length < maxRows && <Button quiet icon="add-outline" label={t('Nowy wiersz', 'New row')} onPress={addRow} />}
      <View style={styles.grow} />
      {expanded && last > 0 && <>
        <Action icon="chevron-back" disabled={current === 0} label={t('Poprzednie wiersze', 'Previous rows')} onPress={() => setPage(current - 1)} size={16} />
        <Txt muted style={{ fontSize: 12 }}>{current + 1} / {last + 1}</Txt>
        <Action icon="chevron-forward" disabled={current === last} label={t('Następne wiersze', 'Next rows')} onPress={() => setPage(current + 1)} size={16} />
      </>}
      {!expanded && open && table.rows.length > previewRows && <Button label={t('Wszystkie wiersze', 'All rows')} onPress={open} />}
    </View>}
  </View>;
}

export function TableEditor({ media, edit, update, close }: {
  media: Media; edit: TableEdit; update: TableChange; close: () => void;
}) {
  const table = useMemo(() => readTable(media.text), [media.text]);
  const column = edit.kind === 'column' ? table?.columns.find(column => column.id === edit.column) : undefined;
  if (!table || (edit.kind === 'column' && edit.column && !column)) return null;
  return <TableSettings media={media} table={table} rename={edit.kind === 'title'} column={column} update={update} close={close} />;
}

function TableSettings({ media, table, rename, column, update, close }: {
  media: Media; table: Table; rename: boolean; column?: Column; update: TableChange; close: () => void;
}) {
  const { t, c } = useUI();
  const labels = useLabels();
  const [name, setName] = useState(rename ? media.title : column?.title ?? '');
  const [kind, setKind] = useState<ColumnKind>(column?.kind ?? 'text');
  const [options, setOptions] = useState(column?.options?.join(', ') ?? '');
  const hasCells = !!column && table.rows.some(row => !!cellValue(row, column.id));
  const optionsList = hasOptions(kind) ? [...new Set(options.split(',').map(value => value.trim()).filter(Boolean))] : [];
  const valid = validLabel(name) && optionsList.length <= maxOptions && optionsList.every(validLabel) &&
    (rename || kind !== 'select' || optionsList.length > 0) && (!hasCells || kind === column?.kind);
  const save = () => {
    if (!valid) return;
    if (rename) {
      if (update(table => table, name.trim())) close();
      return;
    }
    const next: Column = { id: column?.id ?? randomUUID(), title: name.trim(), kind,
      options: kind === 'status' && !optionsList.length
        ? [t('Do zrobienia', 'To do'), t('W toku', 'In progress'), t('Gotowe', 'Done')] : optionsList };
    const applied = update(table => {
      if (!column) return table.columns.length < maxColumns ? { ...table, columns: [...table.columns, next] } : table;
      const current = table.columns.find(item => item.id === column.id);
      if (current?.kind !== kind && table.rows.some(row => !!cellValue(row, column.id))) return table;
      return { ...table, columns: table.columns.map(item => item.id === column.id ? next : item) };
    });
    if (applied) close();
  };
  const remove = () => {
    if (!column) return;
    Alert.alert(t('Usunąć kolumnę wraz z jej danymi?', 'Delete this column and its data?'), column.title, [
      { text: t('Anuluj', 'Cancel'), style: 'cancel' },
      { text: t('Usuń', 'Delete'), style: 'destructive', onPress: () => {
        if (update(table => removeColumn(table, column.id))) close();
      } },
    ]);
  };
  const title = rename ? t('Nazwa tabeli', 'Table name')
    : column ? t('Ustawienia kolumny', 'Column settings') : t('Nowa kolumna', 'New column');
  return <Sheet title={title} close={close} footer={<View style={[styles.row, { justifyContent: 'flex-end' }]}>
    {!rename && column && table.columns.length > 1 && <Button quiet label={t('Usuń kolumnę', 'Delete column')} onPress={remove} />}
    <Button solid disabled={!valid} label={t('Gotowe', 'Done')} onPress={save} />
  </View>}>
    <Field autoFocus value={name} onChangeText={setName} placeholder={rename ? title : t('Nazwa kolumny', 'Column name')}
      maxLength={maxLabel * 2} />
    {!rename && !hasCells && <View style={[styles.row, { flexWrap: 'wrap', gap: 4 }]}>
      {columnKinds.map(type => <Button key={type} quiet active={kind === type} icon={kindIcons[type]} label={labels[type]} onPress={() => setKind(type)} />)}
    </View>}
    {!rename && hasOptions(kind) && <Field value={options} onChangeText={setOptions}
      accessibilityLabel={t('Opcje oddzielone przecinkami', 'Comma-separated options')}
      placeholder={t('Opcje oddzielone przecinkami', 'Comma-separated options')}
      style={{ backgroundColor: c.wash }} maxLength={maxOptions * (maxLabel * 2 + 2)} />}
  </Sheet>;
}

