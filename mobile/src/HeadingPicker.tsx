import React from 'react';
import { Pressable, ScrollView, StyleSheet, View } from 'react-native';
import type { HeadingChoice } from './headingChoices';
import { Action, Icon, Txt, styles, useUI } from './ui';

export function HeadingPicker({ choices, withContext, preview, onPreview, select }: {
  choices: HeadingChoice[]; withContext: boolean; preview?: HeadingChoice;
  onPreview: (choice: HeadingChoice) => void; select: (choice: HeadingChoice) => void;
}) {
  const { c, t } = useUI();
  return <View style={{ borderRadius: 16, padding: 4, backgroundColor: c.sheet, borderWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
    <ScrollView style={{ maxHeight: 160 }} keyboardShouldPersistTaps="always" nestedScrollEnabled>
      {choices.map(choice => {
        const selected = choice.line === preview?.line && choice.link.noteId === preview?.link.noteId;
        return <View key={`${choice.link.noteId}:${choice.line}`} style={[styles.row, { borderRadius: 11, backgroundColor: selected ? c.wash : undefined }]}>
          <Pressable accessibilityRole="button" onPress={() => select(choice)} onLongPress={withContext ? () => onPreview(choice) : undefined}
            style={[styles.row, styles.grow, { minHeight: 44, gap: 9, paddingHorizontal: 10 }]}>
            <Icon name="text-h-two" size={17} color={c.accent} />
            <View style={styles.grow}>
              <Txt numberOfLines={1} style={{ fontWeight: '600', fontSize: 14 }}>{choice.link.heading}</Txt>
              {withContext && <Txt muted numberOfLines={1} style={{ fontSize: 12 }}>{choice.title}</Txt>}
            </View>
          </Pressable>
          {withContext && <Action icon="eye-outline" size={17} color={selected ? c.accent : c.dim}
            label={t('Podejrzyj kontekst', 'Preview context')} onPress={() => onPreview(choice)} />}
        </View>;
      })}
    </ScrollView>
    {withContext && preview && <Txt muted numberOfLines={2} style={{ fontSize: 12, marginHorizontal: 10, paddingVertical: 6, borderTopWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
      {preview.context || t('Brak tekstu pod nagłówkiem', 'No text below this heading')}
    </Txt>}
  </View>;
}
