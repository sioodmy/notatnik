import MaterialCommunityIcons from '@expo/vector-icons/MaterialCommunityIcons';
import { useState } from 'react';
import { Platform, Pressable, StyleSheet, View } from 'react-native';
import { Button, Field, Icon, Sheet, Txt, styles, useUI } from './ui';
import { validVariableName, valueLabel, variableDeclaration, type VariableValue } from './variables';

type Mode = { kind: 'browse' } | { kind: 'create' } | { kind: 'update'; name: string };
const noValues: Record<string, VariableValue> = {};

export function VariablePicker({ book, values = noValues, insert, close }: {
  book: string;
  values?: Record<string, VariableValue>;
  insert: (source: string) => void;
  close: () => void;
}) {
  const { c, language, t } = useUI();
  const entries = Object.entries(values);
  const [mode, setMode] = useState<Mode>(() => ({ kind: entries.length ? 'browse' : 'create' }));
  const [query, setQuery] = useState('');
  const [name, setName] = useState('');
  const [value, setValue] = useState('');
  const [numeric, setNumeric] = useState(true);

  function switchMode(next: Mode) {
    if (mode.kind === next.kind) return;
    if (mode.kind === 'update' || next.kind === 'update') {
      setName('');
      setValue('');
      setNumeric(next.kind !== 'update' || typeof values[next.name] === 'number');
    }
    setMode(next);
  }

  const updating = mode.kind === 'update';
  const target = updating ? mode.name : name.trim();
  const duplicate = !updating && Object.hasOwn(values, target);
  const validName = validVariableName(target);
  const source = duplicate ? undefined : variableDeclaration(target, value, numeric, !updating);
  const valueInvalid = numeric && !!value.trim() && variableDeclaration('value', value, true) === undefined;
  const needle = query.trim().replace(/^\$+/, '').toLocaleLowerCase(language);
  const matches = entries.filter(([key, current]) => key.toLocaleLowerCase(language).includes(needle)
    || valueLabel(current).toLocaleLowerCase(language).includes(needle))
    .sort(([a], [b]) => a.localeCompare(b, language));
  const insertReference = (key: string) => insert('$' + key);
  const submit = () => { if (source) insert(source); };

  const option = (label: string, selected: boolean, onPress: () => void, small = false) => (
    <Pressable accessibilityRole="button" accessibilityState={{ selected }} onPress={onPress}
      style={({ pressed }) => [styles.center, { flex: small ? undefined : 1, minHeight: 44, paddingHorizontal: small ? 10 : 8,
        borderRadius: 10, backgroundColor: selected ? c.sheet : undefined, opacity: pressed ? 0.65 : 1 }]}>
      <Txt style={{ textAlign: 'center', fontSize: small ? 13 : 14, fontWeight: '600', color: selected ? c.accent : c.dim }}>{label}</Txt>
    </Pressable>
  );
  const chip = (key: string, current: VariableValue) => <View style={[styles.row, {
    gap: 7, minHeight: 28, paddingHorizontal: 9, paddingVertical: 4, backgroundColor: c.tint, borderRadius: 8,
  }]}>
    <MaterialCommunityIcons accessible={false} name="brain" size={15} color={c.accent} />
    <Txt numberOfLines={1} style={{ color: c.accent, flexShrink: 1, fontSize: 13 }}>{key}</Txt>
    <Txt numberOfLines={1} style={{ color: c.accent, flexShrink: 1, maxWidth: '60%', fontSize: 13, fontWeight: '700' }}>{valueLabel(current)}</Txt>
  </View>;

  return <Sheet title={updating ? t('Zmień wartość', 'Change value') : t('Wstaw zmienną', 'Insert a variable')}
    close={close} back={updating ? () => switchMode({ kind: 'browse' }) : undefined}
    footer={mode.kind !== 'browse' ? <Button solid icon={updating ? 'checkmark' : 'add'} disabled={!source} onPress={submit}
      label={updating ? t('Zapisz zmianę w notatce', 'Record change in note') : t('Utwórz i wstaw', 'Create and insert')} /> : undefined}
    actions={!updating && <View style={[styles.center, { width: 36, height: 36, borderRadius: 12, backgroundColor: c.tint }]}>
      <MaterialCommunityIcons accessible={false} name="brain" size={20} color={c.accent} />
    </View>}>
    {!updating && <>
      <Txt muted numberOfLines={1} style={styles.small}>{book}</Txt>
      <View style={[styles.row, { backgroundColor: c.wash, borderRadius: 14, padding: 3, gap: 3 }]}>
        {option(t('Z notatnika', 'From notebook'), mode.kind === 'browse', () => switchMode({ kind: 'browse' }))}
        {option(t('Nowa zmienna', 'New variable'), mode.kind === 'create', () => switchMode({ kind: 'create' }))}
      </View>
    </>}

    {mode.kind === 'browse' ? (entries.length ? <>
      <Field value={query} onChangeText={setQuery} autoCorrect={false} autoCapitalize="none" returnKeyType="search"
        onSubmitEditing={matches.length === 1 ? () => insertReference(matches[0][0]) : undefined}
        accessibilityLabel={t('Szukaj zmiennych', 'Search variables')} placeholder={t('Szukaj po nazwie lub wartości…', 'Search by name or value…')} />
      <View style={{ gap: 6 }}>
        {matches.map(([key, current]) => <View key={key} style={[styles.row, { padding: 3, gap: 2, minHeight: 52,
          borderColor: c.line, borderWidth: StyleSheet.hairlineWidth, borderRadius: 13 }]}>
          <Pressable accessibilityRole="button" accessibilityLabel={t('Wstaw', 'Insert') + ' ' + key + ', ' + valueLabel(current)}
            onPress={() => insertReference(key)} style={({ pressed }) => [styles.row, styles.grow, {
              gap: 6, paddingHorizontal: 6, minHeight: 44, borderRadius: 9, backgroundColor: pressed ? c.wash : undefined,
            }]}>
            <View style={[styles.grow, { alignItems: 'flex-start', minWidth: 0, overflow: 'hidden' }]}>{chip(key, current)}</View>
            <Icon name="add" size={20} color={c.accent} />
          </Pressable>
          <Pressable accessibilityRole="button" accessibilityLabel={t('Zmień wartość', 'Change value') + ' ' + key}
            onPress={() => switchMode({ kind: 'update', name: key })}
            style={({ pressed }) => [styles.center, { width: 44, height: 44, borderRadius: 9, backgroundColor: pressed ? c.wash : undefined }]}>
            <Icon name="pencil-outline" size={18} color={c.dim} />
          </Pressable>
        </View>)}
        {!matches.length && <Txt muted style={{ paddingVertical: 8 }}>{t('Brak pasujących zmiennych.', 'No matching variables.')}</Txt>}
      </View>
      <Txt muted style={styles.small}>{t('Wstawiona zmienna pokazuje aktualną wartość z notatnika.', 'Inserted variables show the current value from this notebook.')}</Txt>
    </> : <View style={{ alignItems: 'center', gap: 8, paddingVertical: 12 }}>
      <Txt style={{ fontWeight: '600' }}>{t('Tu pojawią się Twoje zmienne', 'Your variables will appear here')}</Txt>
      <Txt muted style={{ textAlign: 'center' }}>{t('Utwórz zmienną, by użyć jej w innych notatkach.', 'Create a variable to reuse it in other notes.')}</Txt>
      <Button active icon="add" label={t('Utwórz zmienną', 'Create a variable')} onPress={() => switchMode({ kind: 'create' })} />
    </View>) : <>
      {updating && Object.hasOwn(values, target) && <View style={[styles.row, { justifyContent: 'space-between', gap: 8, backgroundColor: c.wash, padding: 10, borderRadius: 12 }]}>
        <Txt muted style={styles.small}>{t('Obecna wartość', 'Current value')}</Txt>
        <View style={{ flexShrink: 1 }}>{chip(target, values[target])}</View>
      </View>}
      {!updating && <View style={{ gap: 5 }}>
        <Txt style={{ fontWeight: '600' }}>{t('Nazwa', 'Name')}</Txt>
        <Field value={name} onChangeText={setName} placeholder={t('np. budżet', 'e.g. budget')}
          accessibilityLabel={t('Nazwa zmiennej', 'Variable name')} autoCapitalize="none" autoCorrect={false} />
        <Txt style={[styles.small, { color: duplicate || (target && !validName) ? c.accent : c.dim }]}>
          {duplicate
            ? t('Ta nazwa już istnieje. Zmień jej wartość w zakładce „Z notatnika”.', 'That name already exists. Change its value under “From notebook”.')
            : t('Zacznij od litery lub _. Użyj _ zamiast spacji.', 'Start with a letter or _. Use _ in place of spaces.')}
        </Txt>
      </View>}
      <View style={{ gap: 5 }}>
        <View style={[styles.row, { justifyContent: 'space-between', gap: 8 }]}>
          <Txt style={{ flexShrink: 1, fontWeight: '600' }}>{updating ? t('Nowa wartość', 'New value') : t('Wartość', 'Value')}</Txt>
          <View style={[styles.row, { backgroundColor: c.wash, borderRadius: 12, padding: 3, gap: 3 }]}>
            {option(t('Liczba', 'Number'), numeric, () => setNumeric(true), true)}
            {option(t('Tekst', 'Text'), !numeric, () => setNumeric(false), true)}
          </View>
        </View>
        <Field value={value} onChangeText={setValue} accessibilityLabel={t('Wartość zmiennej', 'Variable value')}
          placeholder={numeric ? t('np. 120,50', 'e.g. 120.50') : t('np. Opłacono', 'e.g. Paid')}
          keyboardType={numeric && Platform.OS === 'ios' ? 'numbers-and-punctuation' : 'default'}
          returnKeyType="done" onSubmitEditing={submit} />
        {valueInvalid && <Txt style={[styles.small, { color: c.accent }]}>{t('Wpisz liczbę, np. 120,50.', 'Enter a number, e.g. 120.50.')}</Txt>}
      </View>
      <View style={[styles.row, { justifyContent: 'space-between', gap: 8, minHeight: 50,
        borderWidth: StyleSheet.hairlineWidth, borderColor: c.line, padding: 10, borderRadius: 12 }]}>
        <Txt muted style={styles.small}>{t('W notatce', 'In the note')}</Txt>
        {source
          ? <View style={{ flexShrink: 1 }}>{chip(target, numeric ? Number(value.replace(',', '.')) : value.trim())}</View>
          : <Txt muted>—</Txt>}
      </View>
    </>}
  </Sheet>;
}
