import { randomUUID } from 'expo-crypto';
import { useState } from 'react';
import { Pressable, StyleSheet, View } from 'react-native';
import { TranscriptBlock, Voice } from './Audio';
import type { Media } from './model';
import { readStash, type Stash } from './stashData';
import { Action, Button, Field, Icon, Txt, styles, useUI } from './ui';

export function StashWidget({ media, attachments, initiallyOpen, update }: {
  media: Media;
  attachments: Media[];
  initiallyOpen: boolean;
  update?: (apply: (stash: Stash) => Stash) => boolean;
}) {
  const { c, t, language } = useUI();
  const [open, setOpen] = useState(initiallyOpen);
  const [archive, setArchive] = useState(false);
  const [text, setText] = useState('');
  const { items } = readStash(media);
  const archived = items.filter(item => item.archived).length;
  const visible = items.filter(item => !!item.archived === archive).slice().reverse();
  const active = items.length - archived;
  const add = () => {
    const value = text.trim();
    if (!value) return;
    const item = { id: randomUUID(), text: value, createdAt: Date.now() };
    if (update?.(stash => ({ items: [...stash.items, item] }))) setText('');
  };
  return <View style={{ borderColor: c.line, borderWidth: StyleSheet.hairlineWidth, borderRadius: 16, backgroundColor: c.sheet }}>
    <Pressable accessibilityRole="button" accessibilityState={{ expanded: open }} onPress={() => setOpen(!open)}
      style={({ pressed }) => [styles.row, { padding: 12, gap: 10, opacity: pressed ? 0.65 : 1 }]}>
      <View style={[styles.center, { width: 34, height: 34, borderRadius: 10, backgroundColor: c.tint }]}>
        <Icon name="file-tray-outline" color={c.accent} size={19} />
      </View>
      <Txt numberOfLines={1} style={[styles.grow, { fontWeight: '700' }]}>{media.title || 'Stash'}</Txt>
      <Txt muted style={styles.small}>{active}</Txt>
      <Icon name={open ? 'chevron-down' : 'chevron-forward'} size={15} color={c.dim} />
    </Pressable>
    {open && <View style={{ gap: 8, paddingHorizontal: 12, paddingBottom: 12 }}>
      {(archived > 0 || archive) && <View style={[styles.row, { gap: 6 }]}>
        <Button label={t('Aktywne', 'Active')} active={!archive} onPress={() => setArchive(false)} />
        <Button label={`${t('Archiwum', 'Archive')} · ${archived}`} active={archive} onPress={() => setArchive(true)} />
      </View>}
      {!visible.length && <Txt muted style={styles.small}>{archive
        ? t('Archiwum jest puste.', 'The archive is empty.')
        : t('Brak aktywnych szybkich notatek.', 'No active quick notes.')}</Txt>}
      {visible.map(item => <View key={item.id} style={{ gap: 5, padding: 10, borderRadius: 11, backgroundColor: c.wash }}>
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
      </View>)}
      {!archive && update && <View style={{ gap: 4 }}>
        <Field multiline value={text} onChangeText={setText} placeholder={t('Nowa szybka notatka…', 'New quick note…')} />
        <Button icon="add-outline" label={t('Dodaj', 'Add')} onPress={add} disabled={!text.trim()} style={{ alignSelf: 'flex-end' }} />
      </View>}
    </View>}
  </View>;
}
