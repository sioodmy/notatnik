import { Buffer } from 'buffer';
import { randomUUID } from 'expo-crypto';
import { useState } from 'react';
import { Pressable, StyleSheet, View } from 'react-native';
import Animated from 'react-native-reanimated';
import { TranscriptBlock, Voice } from './Audio';
import type { Media } from './model';
import { quickNoteEntrance } from './QuickCapture';
import { readStash, type Stash } from './stashData';
import { Action, Button, Field, Icon, Txt, styles, useUI } from './ui';

export function StashWidget({ media, attachments, initiallyOpen, update, rename }: {
  media: Media;
  attachments: Media[];
  initiallyOpen: boolean;
  update?: (apply: (stash: Stash) => Stash) => boolean;
  rename?: (title: string) => boolean;
}) {
  const { c, t, language, reduced } = useUI();
  const [open, setOpen] = useState(initiallyOpen);
  const [archive, setArchive] = useState(false);
  const [text, setText] = useState('');
  const [name, setName] = useState<string>();
  const [added, setAdded] = useState<{ id: string; at: number }>();
  const title = name?.trim();
  const validTitle = !!title && Buffer.byteLength(title) <= 4096;
  const { items } = readStash(media);
  const archived = items.filter(item => item.archived).length;
  const visible = items.filter(item => !!item.archived === archive).slice().reverse();
  const active = items.length - archived;
  const add = () => {
    const value = text.trim();
    if (!value) return;
    const item = { id: randomUUID(), text: value, createdAt: Date.now() };
    if (update?.(stash => ({ items: [...stash.items, item] }))) {
      setAdded({ id: item.id, at: Date.now() });
      setText('');
    }
  };
  const saveName = () => { if (validTitle && rename?.(title)) setName(undefined); };
  return <View style={{ borderColor: c.line, borderWidth: StyleSheet.hairlineWidth, borderRadius: 16, backgroundColor: c.sheet }}>
    <View style={styles.row}>
      <Pressable accessibilityRole="button" accessibilityState={{ expanded: open }} onPress={() => setOpen(!open)}
        style={({ pressed }) => [styles.row, styles.grow, { padding: 12, gap: 10, opacity: pressed ? 0.65 : 1 }]}>
        <View style={[styles.center, { width: 34, height: 34, borderRadius: 10, backgroundColor: c.tint }]}>
          <Icon name="file-tray-outline" color={c.accent} size={19} />
        </View>
        <Txt numberOfLines={1} style={[styles.grow, { fontWeight: '700' }]}>{media.title || 'Stash'}</Txt>
        <Txt muted style={styles.small}>{active}</Txt>
        <Icon name={open ? 'chevron-down' : 'chevron-forward'} size={15} color={c.dim} />
      </Pressable>
      {rename && <Action icon="pencil-outline" size={17} color={c.dim} label={t('Zmień nazwę stashu', 'Rename stash')}
        onPress={() => { setOpen(true); setName(media.title); }} />}
    </View>
    {open && <View style={{ gap: 8, paddingHorizontal: 12, paddingBottom: 12 }}>
      {rename && name !== undefined && <View style={{ gap: 4 }}>
        <Field autoFocus selectTextOnFocus value={name} onChangeText={setName}
          accessibilityLabel={t('Nazwa stashu', 'Stash name')} placeholder={t('Nazwa stashu', 'Stash name')}
          returnKeyType="done" onSubmitEditing={saveName} />
        <View style={[styles.row, { justifyContent: 'flex-end' }]}>
          <Button quiet label={t('Anuluj', 'Cancel')} onPress={() => setName(undefined)} />
          <Button solid label={t('Zapisz', 'Save')} disabled={!validTitle} onPress={saveName} />
        </View>
      </View>}
      {(archived > 0 || archive) && <View style={[styles.row, { gap: 6 }]}>
        <Button label={t('Aktywne', 'Active')} active={!archive} onPress={() => setArchive(false)} />
        <Button label={`${t('Archiwum', 'Archive')} · ${archived}`} active={archive} onPress={() => setArchive(true)} />
      </View>}
      {!visible.length && <Txt muted style={styles.small}>{archive
        ? t('Archiwum jest puste.', 'The archive is empty.')
        : t('Brak aktywnych szybkich notatek.', 'No active quick notes.')}</Txt>}
      {visible.map(item => <Animated.View key={item.id}
        entering={!reduced && added?.id === item.id && Date.now() - added.at < 450 ? quickNoteEntrance : undefined}
        style={{ gap: 5, padding: 10, borderRadius: 11, backgroundColor: c.wash }}>
        <View style={[styles.row, { justifyContent: 'space-between' }]}>
          <Txt muted style={styles.small}>{new Date(item.createdAt).toLocaleString(language === 'pl' ? 'pl-PL' : 'en-GB',
            { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })}</Txt>
          {update && <Action icon={archive ? 'arrow-undo-outline' : 'archive-outline'}
            label={archive ? t('Przywróć', 'Restore') : t('Archiwizuj', 'Archive')} color={c.dim} size={17}
            style={{ width: 34, height: 34 }} onPress={() => update(stash => ({
              items: stash.items.map(entry => entry.id === item.id ? { ...entry, archived: !archive } : entry),
            }))} />}
        </View>
        {!!item.text && <Txt selectable style={{ lineHeight: 22 }}>{item.text}</Txt>}
        {item.attachments?.map(id => {
          const clip = attachments.find(attachment => attachment.id === id);
          if (clip?.kind === 'transcript') return <TranscriptBlock key={id} block={clip} />;
          return clip?.kind === 'audio' && clip.files[0] ? <Voice key={id} file={clip.files[0]}
            title={clip.title} peaks={clip.peaks} transcript={clip.transcript} media={clip} /> : null;
        })}
      </Animated.View>)}
      {!archive && update && <View style={{ gap: 4 }}>
        <Field multiline value={text} onChangeText={setText} placeholder={t('Nowa szybka notatka…', 'New quick note…')} />
        <Button icon="add-outline" label={t('Dodaj', 'Add')} onPress={add} disabled={!text.trim()} style={{ alignSelf: 'flex-end' }} />
      </View>}
    </View>}
  </View>;
}
