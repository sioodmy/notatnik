import { useEffect, useState } from 'react';
import { ActivityIndicator, Pressable, StyleSheet, View } from 'react-native';
import { loadWebPreview, type Article } from './feeds';
import { linkLabel, webParts, type WebLink } from './noteLinks';
import { Action, Icon, Txt, styles, useUI } from './ui';

export function WebPreview({ link, privateNote, open, read, collapse }: {
  link: WebLink;
  privateNote: boolean;
  open: () => void;
  read: (article: Article, error?: string) => void;
  collapse?: () => void;
}) {
  const { c, t } = useUI();
  const [result, setResult] = useState<Awaited<ReturnType<typeof loadWebPreview>>>();
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let active = true;
    void loadWebPreview(link.url, privateNote, attempt > 0).then(result => {
      if (active) setResult(result);
    });
    return () => { active = false; };
  }, [link.url, privateNote, attempt]);

  const article = result?.kind === 'article' ? result.article : undefined;
  const domain = webParts(link.url)?.[2]?.replace(/^www\./i, '');
  return <View style={{ width: '100%', maxWidth: 560, alignSelf: 'flex-start', marginTop: 6, marginBottom: 8,
    padding: 10, gap: 8, borderRadius: 15, backgroundColor: c.sheet,
    borderWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
    <View style={[styles.row, { gap: 8 }]}>
      <View style={[styles.center, { width: 32, height: 32, borderRadius: 9, backgroundColor: c.tint }]}>
        <Icon name="newspaper-outline" size={16} color={c.accent} />
      </View>
      <View style={styles.grow}>
        <Txt muted numberOfLines={1} style={{ fontSize: 11 }}>{domain}</Txt>
        <Txt numberOfLines={2} style={{ fontSize: 14, fontWeight: '700' }}>{article?.title || linkLabel(link)}</Txt>
      </View>
      <Action icon="open-outline" label={t('Otwórz w przeglądarce', 'Open in browser')} onPress={open}
        size={16} color={c.dim} style={{ width: 38, height: 38 }} />
      {collapse && <Action icon="contract-outline" label={t('Zwiń do chipa', 'Collapse to chip')} onPress={collapse}
        size={17} color={c.dim} style={{ width: 38, height: 38, marginLeft: -5 }} />}
    </View>
    {article ? <>
      {!!article.excerpt && <Txt numberOfLines={3} style={{ color: c.copy, fontSize: 13, lineHeight: 19 }}>{article.excerpt}</Txt>}
      <Pressable accessibilityRole="button" onPress={() => read(article, result?.kind === 'article' ? result.error : undefined)}
        style={[styles.row, { alignSelf: 'flex-start', minHeight: 36, gap: 6 }]}>
        <Txt style={{ color: c.accent, fontSize: 13, fontWeight: '700' }}>{t('Otwórz czytnik', 'Open reader')}</Txt>
      </Pressable>
    </> : !result ? <ActivityIndicator size="small" accessibilityLabel={t('Wczytywanie podglądu', 'Loading preview')}
      color={c.accent} style={{ alignSelf: 'flex-start' }} /> : <>
      <Txt muted style={{ fontSize: 13 }}>{t('Podgląd czytnika jest niedostępny.', 'Reader preview is unavailable.')}</Txt>
      <Pressable accessibilityRole="button" onPress={() => { setResult(undefined); setAttempt(value => value + 1); }}
        style={{ alignSelf: 'flex-start', minHeight: 36, justifyContent: 'center' }}>
        <Txt muted style={{ fontSize: 13, fontWeight: '600' }}>{t('Spróbuj ponownie', 'Try again')}</Txt>
      </Pressable>
    </>}
  </View>;
}
