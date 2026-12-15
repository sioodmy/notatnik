import { useEffect, useState } from 'react';
import { ActivityIndicator, Image, StyleSheet, View } from 'react-native';
import { linkLabel, type WebLink } from './noteLinks';
import { loadSocialPreview, type socialPreviewSource } from './socialPreviews';
import { Action, Txt, styles, useUI } from './ui';

export function SocialPreview({ link, source, open, collapse }: {
  link: WebLink;
  source: NonNullable<ReturnType<typeof socialPreviewSource>>;
  open: () => void;
  collapse?: () => void;
}) {
  const { c, t } = useUI();
  const { endpoint, provider } = source;
  const [loaded, setLoaded] = useState<{ endpoint: string; preview: Awaited<ReturnType<typeof loadSocialPreview>> }>();
  const [failedImage, setFailedImage] = useState<string>();
  useEffect(() => {
    let active = true;
    void loadSocialPreview(provider, endpoint).then(preview => {
      if (active) setLoaded({ endpoint, preview });
    });
    return () => { active = false; };
  }, [provider, endpoint]);

  const preview = loaded?.endpoint === endpoint ? loaded.preview : undefined;
  const badge = provider === 'X / Twitter' ? '𝕏' : provider === 'Bluesky' ? '🦋' : '▶';
  return <View style={{ width: '100%', maxWidth: 440, alignSelf: 'flex-start', marginTop: 6, marginBottom: 8,
    padding: 9, gap: 7, borderRadius: 15, backgroundColor: c.sheet,
    borderWidth: StyleSheet.hairlineWidth, borderColor: c.line }}>
    <View style={[styles.row, { gap: 8 }]}>
      <View style={[styles.center, { width: 32, height: 32, borderRadius: 9, backgroundColor: c.tint }]}>
        <Txt style={{ color: c.accent, fontSize: 16 }}>{badge}</Txt>
      </View>
      <View style={styles.grow}>
        <Txt muted numberOfLines={1} style={{ fontSize: 11 }}>{provider}</Txt>
        <Txt numberOfLines={1} style={{ fontSize: 14, fontWeight: '700' }}>{preview?.title || linkLabel(link)}</Txt>
      </View>
      <Action icon="open-outline" label={t('Otwórz link', 'Open link')} onPress={open}
        size={16} color={c.dim} style={{ width: 38, height: 38 }} />
      {collapse && <Action icon="contract-outline" label={t('Zwiń do chipa', 'Collapse to chip')} onPress={collapse}
        size={17} color={c.dim} style={{ width: 38, height: 38, marginLeft: -5 }} />}
    </View>
    {!!preview?.detail && <Txt numberOfLines={3} style={{ color: c.copy, fontSize: 13, lineHeight: 18 }}>{preview.detail}</Txt>}
    {preview?.image && failedImage !== preview.image && <Image
      source={{ uri: preview.image }} resizeMode="contain"
      onError={() => setFailedImage(preview.image)}
      style={{ width: '100%', aspectRatio: 2, borderRadius: 10, backgroundColor: c.wash }} />}
    {loaded?.endpoint !== endpoint && <ActivityIndicator size="small" color={c.accent} style={{ alignSelf: 'flex-start' }} />}
  </View>;
}
