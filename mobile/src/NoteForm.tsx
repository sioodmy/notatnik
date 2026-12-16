import { randomUUID } from 'expo-crypto';
import { useRef, useState } from 'react';
import { Pressable, StyleSheet, View } from 'react-native';
import { today } from './dates';
import { accents, newField, readForm, responseError, validForm, type FormField, type TableForm, type TableSource } from './formData';
import type { Media } from './model';
import { kindIcons, TableValue } from './NoteTable';
import { maxCell, maxLabel, normalizeInput, validLabel, validValue, type TableRow } from './tableData';
import { Action, Button, Field, Icon, Row, Sheet, Txt, styles, useUI } from './ui';

export type SubmitResponse = (source: TableSource, form: TableForm, row: TableRow) => Promise<'saved' | 'draft' | false>;
const divider = StyleSheet.hairlineWidth;
const colors = { blue: '#315fbd', green: '#247456', purple: '#7846b2' };

export function NoteForm({ media, sources, edit, submit }: {
  media: Media; sources: TableSource[]; edit?: () => void; submit?: SubmitResponse;
}) {
  const form = readForm(media);
  if (!form) return <Txt muted>{media.title}</Txt>;
  const source = sources.find(item => item.media.id === form.table);
  return <FormCard key={media.text} title={media.title} form={form} source={source} edit={edit} submit={submit} />;
}

function FormCard({ title, form, source, edit, submit }: {
  title: string; form: TableForm; source?: TableSource; edit?: () => void; submit?: SubmitResponse;
}) {
  const { c, t } = useUI();
  const accent = form.accent === 'theme' ? c.accent : colors[form.accent];
  const [values, setValues] = useState<Record<string, string>>({});
  const [open, setOpen] = useState<string>();
  const [pending, setPending] = useState(false);
  const [message, setMessage] = useState<{ text: string; success?: boolean }>();
  const sending = useRef(false);
  const requestId = useRef<string | undefined>(undefined);
  const fields = form.fields.flatMap(field => {
    const column = source?.table.columns.find(column => column.id === field.column);
    return column ? [{ field, column }] : [];
  });
  const store = async () => {
    if (!source || !submit || sending.current) return;
    const cells = Object.fromEntries(fields.flatMap(({ field, column }) => {
      const value = normalizeInput(column.kind, values[column.id] ?? (field.today && column.kind === 'date' ? today() : ''));
      return value.trim() ? [[column.id, value]] : [];
    }));
    const invalidNumber = fields.find(({ column }) => column.kind === 'number'
      && cells[column.id] && !validValue('number', cells[column.id]));
    if (invalidNumber) {
      const label = invalidNumber.field.label || invalidNumber.column.title;
      setMessage({ text: t(`Wpisz poprawną liczbę w polu „${label}”.`, `Enter a valid number in “${label}”.`) });
      return;
    }
    const row = { id: requestId.current ?? randomUUID(), cells };
    const error = responseError(source.table, form, row);
    if (error) {
      setMessage({ text: {
        full: t('Tabela osiągnęła limit danych.', 'The table has reached its data limit.'),
        empty: t('Uzupełnij przynajmniej jedno pole.', 'Fill in at least one field.'),
        required: t('Uzupełnij pola oznaczone gwiazdką.', 'Fill in the fields marked with an asterisk.'),
        schema: t('Tabela się zmieniła. Sprawdź ustawienia i wartości formularza.', 'The table changed. Check the form settings and values.'),
      }[error] });
      return;
    }
    requestId.current = row.id;
    sending.current = true;
    setOpen(undefined);
    setPending(true);
    setMessage(undefined);
    try {
      const result = await submit(source, form, row);
      if (result) {
        setValues({});
        requestId.current = undefined;
        setMessage({ success: true, text: result === 'draft'
          ? t('Dodano do tabeli w szkicu. Zapisz notatkę, aby zachować wpis.', 'Added to the draft table. Save the note to keep the entry.')
          : t('Dodano wpis do tabeli.', 'Entry added to the table.') });
      } else {
        setMessage({ text: t('Nie udało się dodać wpisu. Sprawdź tabelę lub spróbuj ponownie.', 'Could not add the entry. Check the table or try again.') });
      }
    } finally {
      sending.current = false;
      setPending(false);
    }
  };

  return <View style={{ overflow: 'hidden', borderRadius: 18, borderWidth: divider, borderColor: c.line, backgroundColor: c.sheet }}>
    <View style={{ padding: 16, gap: 8, backgroundColor: accent + '14', borderBottomWidth: divider, borderColor: c.line }}>
      <View style={[styles.row, { alignItems: 'center', gap: 11 }]}>
        <View style={[styles.center, { width: 40, height: 40, borderRadius: 12, backgroundColor: accent + '21' }]}>
          <Icon name="clipboard-outline" size={20} color={accent} />
        </View>
        <Txt accessibilityRole="header" style={[styles.grow, styles.heading, { fontSize: 21 }]}>{title}</Txt>
        {edit && <Action icon="options-outline" label={t('Ustawienia formularza', 'Form settings')} color={accent} onPress={edit} />}
      </View>
      {!!form.description && <Txt muted style={{ lineHeight: 20 }}>{form.description}</Txt>}
    </View>
    <View style={{ padding: 16, gap: 15 }}>
      {fields.map(({ field, column }) => {
        const label = field.label || column.title;
        return <View key={field.column} style={{ gap: 5 }}>
          <View style={[styles.row, { gap: 6 }]}>
            <Icon name={kindIcons[column.kind]} size={14} color={c.dim} />
            <Txt style={{ fontSize: 14, fontWeight: '700', flexShrink: 1 }}>{label}{field.required && <Txt style={{ color: accent }}> *</Txt>}</Txt>
          </View>
          {!!field.hint && <Txt muted style={{ fontSize: 13 }}>{field.hint}</Txt>}
          <TableValue form label={label} column={column} value={values[column.id] ?? (field.today && column.kind === 'date' ? today() : '')}
            change={submit && !pending ? value => {
              requestId.current = undefined;
              setMessage(undefined);
              setValues(previous => ({ ...previous, [column.id]: value }));
            } : undefined}
            open={open === column.id} toggle={submit && !pending ? () => setOpen(open === column.id ? undefined : column.id) : undefined} />
        </View>;
      })}
      {!fields.length && <Txt muted>{source
        ? t('Wybierz pola, które mają się pojawić w formularzu.', 'Choose which fields to include in the form.')
        : form.table ? t('Połączona tabela jest niedostępna.', 'The linked table is unavailable.')
          : t('Wybierz tabelę z tego notatnika, do której mają trafiać wpisy.', 'Choose a table in this notebook for new entries.')}</Txt>}
      {message && <Txt accessibilityLiveRegion="polite" style={{ color: message.success ? c.ink : c.accent, fontSize: 13 }}>{message.text}</Txt>}
      {!!fields.length && source && <View style={{ gap: 7 }}>
        <Txt muted style={{ fontSize: 12 }}>{t('Tabela', 'Table')} · {source.media.title}</Txt>
        {(submit || pending) && <Button solid={form.accent === 'theme'} disabled={pending} icon="arrow-forward-outline"
          style={form.accent !== 'theme' ? { backgroundColor: accent + '19' } : undefined}
          label={pending ? t('Zapisywanie…', 'Saving…') : form.button || t('Dodaj wpis', 'Add entry')} onPress={() => void store()} />}
      </View>}
      {!fields.length && edit && <Button label={t('Skonfiguruj formularz', 'Set up form')} icon="settings-outline" onPress={edit} />}
    </View>
  </View>;
}

export function FormEditor({ media, sources, close, save, remove }: {
  media: Media; sources: TableSource[]; close: () => void; save: (title: string, form: TableForm) => void; remove: () => void;
}) {
  const { c, t } = useUI();
  const [title, setTitle] = useState(media.title);
  const [form, setForm] = useState(() => readForm(media)!);
  const [screen, setScreen] = useState<'tables' | 'preview' | 'settings'>('settings');
  const [fieldId, setFieldId] = useState<string>();
  const [query, setQuery] = useState('');
  const source = sources.find(item => item.media.id === form.table);
  const selected = form.fields.find(field => field.column === fieldId);
  const column = source?.table.columns.find(column => column.id === fieldId);
  const changeFields = (fields: FormField[]) => setForm(previous => ({ ...previous, fields }));
  const changeField = (field: FormField) => changeFields(form.fields.map(previous => previous.column === field.column ? field : previous));
  const move = (index: number, direction: number) => {
    const next = form.fields.slice();
    [next[index], next[index + direction]] = [next[index + direction], next[index]];
    changeFields(next);
  };
  const cancel = () => { setFieldId(undefined); setScreen('settings'); };
  const done = <Button solid label={t('Zapisz formularz', 'Save form')} disabled={!validLabel(title.trim()) || !validForm(form)}
    onPress={() => save(title.trim(), form)} />;
  if (screen === 'tables') return <Sheet title={t('Połącz z tabelą', 'Link a table')} back={cancel} close={close}>
    {!!sources.length && <Field value={query} onChangeText={setQuery} placeholder={t('Szukaj tabeli lub notatki…', 'Find a table or note…')} />}
    {sources.filter(item => `${item.media.title} ${item.noteTitle}`.toLowerCase().includes(query.trim().toLowerCase())).map(item =>
      <Row key={item.media.id} icon="grid-outline" label={item.media.title}
        detail={item.local ? t('Ta notatka', 'This note') : item.noteTitle || t('Bez tytułu', 'Untitled')}
        end={<Icon name={item.media.id === form.table ? 'checkmark' : 'chevron-forward'} size={17} color={c.accent} />}
        onPress={() => {
          if (item.media.id !== form.table) setForm({ ...form, table: item.media.id, fields: item.table.columns.map(col => newField(col.id)) });
          cancel();
        }} />)}
    {!sources.length && <Txt muted>{t('Najpierw wstaw tabelę do notatki w tym notatniku.', 'First insert a table into a note in this notebook.')}</Txt>}
  </Sheet>;
  if (screen === 'preview') return <Sheet title={t('Podgląd formularza', 'Form preview')} back={cancel} close={close} footer={done}>
    <FormCard title={title} form={form} source={source} />
  </Sheet>;
  if (selected && column) return <Sheet title={column.title} back={cancel} close={close}
    footer={<Button solid label={t('Gotowe', 'Done')} onPress={cancel} />}>
    <Txt muted>{t('Etykieta pola', 'Field label')}</Txt>
    <Field value={selected.label} placeholder={column.title} maxLength={maxLabel} onChangeText={label => changeField({ ...selected, label })} />
    <Txt muted>{t('Podpowiedź pod etykietą', 'Help text below the label')}</Txt>
    <Field value={selected.hint} placeholder={t('Opcjonalna podpowiedź', 'Optional help text')} maxLength={maxCell} onChangeText={hint => changeField({ ...selected, hint })} />
    <Row icon={selected.required ? 'checkbox-outline' : 'square-outline'} label={t('Pole wymagane', 'Required field')}
      onPress={() => changeField({ ...selected, required: !selected.required })} end={<View />} />
    {column.kind === 'date' && <Row icon={selected.today ? 'checkbox-outline' : 'square-outline'} label={t('Domyślnie dzisiejsza data', 'Default to today')}
      onPress={() => changeField({ ...selected, today: !selected.today })} end={<View />} />}
    <Button quiet icon="eye-off-outline" label={t('Ukryj pole w formularzu', 'Hide field from form')}
      onPress={() => { changeFields(form.fields.filter(field => field.column !== column.id)); cancel(); }} />
  </Sheet>;

  const available = source?.table.columns.filter(column => !form.fields.some(field => field.column === column.id)) ?? [];
  const labels = { theme: t('Motyw', 'Theme'), blue: t('Niebieski', 'Blue'), green: t('Zielony', 'Green'), purple: t('Fioletowy', 'Purple') };
  return <Sheet title={t('Ustawienia formularza', 'Form settings')} close={close} footer={done}
    actions={<Action icon="eye-outline" label={t('Podgląd', 'Preview')} onPress={() => setScreen('preview')} />}>
    <Row icon="grid-outline" label={source?.media.title ?? t('Wybierz tabelę', 'Choose a table')}
      detail={source?.local ? t('Ta notatka', 'This note') : source?.noteTitle || t('Z tego samego notatnika', 'In this notebook')}
      onPress={() => setScreen('tables')} />
    <Txt muted>{t('Tytuł', 'Title')}</Txt>
    <Field value={title} onChangeText={setTitle} maxLength={maxLabel} />
    <Txt muted>{t('Opis i tekst przycisku', 'Description and button text')}</Txt>
    <Field multiline value={form.description} maxLength={maxCell} placeholder={t('Dodaj krótki opis', 'Add a short description')}
      onChangeText={description => setForm({ ...form, description })} />
    <Field value={form.button} maxLength={maxLabel} placeholder={t('Dodaj wpis', 'Add entry')}
      onChangeText={button => setForm({ ...form, button })} />
    <View style={[styles.row, { flexWrap: 'wrap', gap: 5 }]}>
      {accents.map(accent => <Button key={accent} active={form.accent === accent}
        style={{ borderWidth: divider, borderColor: accent === 'theme' ? c.accent : colors[accent] }}
        label={labels[accent]} onPress={() => setForm({ ...form, accent })} />)}
    </View>
    {source && <View style={{ borderTopWidth: divider, borderColor: c.line, paddingTop: 10 }}>
      <Txt style={{ fontWeight: '700' }}>{t('Pola formularza', 'Form fields')}</Txt>
      <Txt muted style={{ fontSize: 13 }}>{t('Dotknij pola, aby zmienić etykietę lub ustawić je jako wymagane.', 'Tap a field to edit its label or make it required.')}</Txt>
      {form.fields.map((field, index) => {
        const col = source.table.columns.find(column => column.id === field.column);
        return <View key={field.column} style={[styles.row, { borderBottomWidth: divider, borderColor: c.line }]}>
          <Pressable onPress={() => col ? setFieldId(col.id) : changeFields(form.fields.filter(item => item !== field))}
            accessibilityRole="button" style={[styles.row, styles.grow, { minHeight: 46, gap: 6 }]}>
            <Icon name={col ? kindIcons[col.kind] : 'close-circle-outline'} size={16} color={c.dim} />
            <Txt numberOfLines={1} style={styles.grow}>{field.label || col?.title || t('Usuń brakującą kolumnę', 'Remove missing column')}{field.required ? ' *' : ''}</Txt>
          </Pressable>
          <Action icon="arrow-up-outline" label={t('Przesuń pole wyżej', 'Move field up')} disabled={index === 0} onPress={() => move(index, -1)} size={16} />
          <Action icon="arrow-down-outline" label={t('Przesuń pole niżej', 'Move field down')} disabled={index === form.fields.length - 1} onPress={() => move(index, 1)} size={16} />
        </View>;
      })}
      {available.map(col => <Button key={col.id} icon="add-outline" label={col.title}
        onPress={() => changeFields([...form.fields, newField(col.id)])} style={{ alignSelf: 'flex-start' }} />)}
    </View>}
    <Button quiet icon="trash-outline" label={t('Usuń formularz', 'Delete form')} onPress={remove} />
  </Sheet>;
}
