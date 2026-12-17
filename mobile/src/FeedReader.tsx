import { useEffect, useState } from 'react';
import { ActivityIndicator, Linking, Platform, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { FeedImage } from './FeedImage';
import { formatFeedDate } from './feedFormat';
import { errorCode, loadFeedArticle, loadWebPreview, type Article, type ArticleBlock, type Feed, type FeedItem, type FeedSpan } from './feeds';

import { faviconUrl, webParts } from './noteLinks';
import { Action, Icon, Layer, Txt, styles, typeface, useBack, useUI } from './ui';

function openUrl(url: string) {
  void Linking.openURL(url).catch(() => {});
}

function errorMessage(code: string | undefined, t: (pl: string, en: string) => string) {
  switch (code) {
    case 'blocked': return t('Ten adres jest niedostępny dla lokalnego czytnika.', 'This address is not available to the local reader.');
    case 'timeout': return t('Strona nie odpowiedziała na czas.', 'The page timed out.');
    case 'empty': return t('Kanał nie zawiera treści tego artykułu.', 'The feed does not include this article\'s content.');
    case 'feed-unsupported': return t('Zaktualizuj aplikację, aby otwierać artykuły.', 'Update the app to open articles.');
    default: return t('Spróbuj ponownie albo otwórz artykuł w przeglądarce.', 'Try again or open the article in your browser.');
  }
}

function Spans({ spans }: { spans: FeedSpan[] }) {
  const { c } = useUI();
  const mono = Platform.select({ ios: 'Menlo', android: 'monospace', default: 'monospace' });
  return <>
    {spans.map((span, index) => {
      const style = {
        ...typeface(span.bold ? '700' : '400', !!span.italic),
        color: span.href ? c.accent : span.code ? c.accent : undefined,
        textDecorationLine: span.href ? ('underline' as const) : undefined,
        backgroundColor: span.code ? c.wash : undefined,
        ...(span.code ? { fontFamily: mono } : {}),
      };
      return span.href
        ? <Text key={index} style={style} onPress={() => openUrl(span.href!)} suppressHighlighting>{span.text}</Text>
        : <Text key={index} style={style}>{span.text}</Text>;
    })}
  </>;
}

function BlockView({ block, skipHero, heroImage, privateNote }: {
  block: ArticleBlock;
  skipHero: boolean;
  heroImage?: string | null;
  privateNote: boolean;
}) {
  const { c } = useUI();
  const mono = Platform.select({ ios: 'Menlo', android: 'monospace', default: 'monospace' });
  switch (block.type) {
    case 'paragraph':
      return <Text selectable style={{ fontSize: 17.5, lineHeight: 29, color: c.copy, ...typeface('400'), letterSpacing: -0.22 }}>
        <Spans spans={block.spans} />
      </Text>;
    case 'heading': {
      const size = block.level <= 1 ? 25 : block.level === 2 ? 22 : block.level === 3 ? 19 : 17;
      return <Text selectable style={{ fontSize: size, lineHeight: size * 1.32, color: c.ink, ...typeface('700'), letterSpacing: -0.5, marginTop: 6 }}>
        <Spans spans={block.spans} />
      </Text>;
    }
    case 'quote':
      return <View style={{ borderLeftWidth: 2, borderLeftColor: c.accent, paddingLeft: 14 }}>
        <Text selectable style={{ fontSize: 16.5, lineHeight: 27, color: c.dim, ...typeface('400'), fontStyle: 'italic' }}>
          <Spans spans={block.spans} />
        </Text>
      </View>;
    case 'list':
      return <View style={{ gap: 8 }}>
        {block.items.map((item, index) => (
          <View key={index} style={[styles.row, { alignItems: 'flex-start', gap: 10 }]}>
            <Txt muted style={{ width: 22, fontSize: 15.5, lineHeight: 27 }}>{block.ordered ? `${index + 1}.` : '•'}</Txt>
            <Text selectable style={[styles.grow, { fontSize: 16.5, lineHeight: 27, color: c.copy, ...typeface('400') }]}>
              <Spans spans={item} />
            </Text>
          </View>
        ))}
      </View>;
    case 'code':
      return <View style={{ width: '100%', padding: 14, borderRadius: 10, backgroundColor: c.wash }}>
        <Text selectable style={{ fontFamily: mono, fontSize: 13, lineHeight: 20, color: c.ink }}>{block.text}</Text>
      </View>;
    case 'image': {
      if (skipHero && heroImage === block.url) return null;
      const ratio = block.width && block.height && block.width > 0 && block.height > 0
        ? block.width / block.height : 16 / 9;
      const caption = (block.caption || block.alt || '').trim();
      return <View style={{ width: '100%', gap: 7 }}>
        <FeedImage url={block.url} privateNote={privateNote}
          style={{ width: '100%', aspectRatio: Math.max(0.5, Math.min(2.4, ratio)), borderRadius: 14 }}
          resizeMode="contain" />
        {!!caption && <Txt muted style={{ fontSize: 12.5, lineHeight: 18 }}>{caption}</Txt>}
      </View>;
    }
    case 'divider':
      return <View style={{ width: '100%', height: StyleSheet.hairlineWidth, backgroundColor: c.line, marginVertical: 4 }} />;
    default:
      return null;
  }
}

function ReaderContent({ article, error, web, privateNote }: {
  article: Article;
  error?: string;
  web: boolean;
  privateNote: boolean;
}) {
  const { c, t, language } = useUI();
  const insets = useSafeAreaInsets();
  let skippedHero = false;
  const details = [article.byline?.trim(), article.published ? formatFeedDate(article.published, language) : ''].filter(Boolean).join(' · ');
  return <ScrollView
    style={styles.grow}
    contentContainerStyle={{ alignItems: 'center', paddingHorizontal: 22, paddingTop: 10, paddingBottom: insets.bottom + 72 }}
    showsVerticalScrollIndicator={false}>
    <View style={{ width: '100%', maxWidth: 682, gap: 18 }}>
      {!!error && <View style={{ paddingHorizontal: 12, paddingVertical: 8, borderRadius: 10, backgroundColor: c.wash }}>
        <Txt muted style={{ fontSize: 12.5 }}>{web
          ? t('Nie udało się odświeżyć artykułu. Pokazano zapisaną kopię.', 'Could not refresh the article. Showing the saved copy.')
          : t('Nie udało się odświeżyć artykułu — pokazano treść z kanału.', 'Could not refresh the article — showing content from the feed.')}</Txt>
      </View>}
      {!!article.heroImage && <FeedImage url={article.heroImage} privateNote={privateNote}
        style={{ width: '100%', aspectRatio: 16 / 9, borderRadius: 18 }} />}
      <View style={{ gap: 10 }}>
        {!!article.siteName?.trim() && <Txt style={{ fontSize: 12.5, fontWeight: '600', color: c.accent }}>
          {article.siteName.trim()}
        </Txt>}
        <Text selectable style={{ fontSize: 32, lineHeight: 38, color: c.ink, ...typeface('700'), letterSpacing: -1.1 }}>
          {article.title}
        </Text>
        {!!details && <Txt muted style={{ fontSize: 13.5, lineHeight: 19 }}>{details}</Txt>}
      </View>
      <View style={{ height: StyleSheet.hairlineWidth, backgroundColor: c.line }} />
      {article.blocks.map((block, index) => {
        const skip = !skippedHero && block.type === 'image' && article.heroImage === block.url;
        if (skip) skippedHero = true;
        if (skip) return null;
        return <BlockView key={index} block={block} skipHero={false} heroImage={article.heroImage}
          privateNote={privateNote} />;
      })}
      {!!article.url && <Pressable accessibilityRole="link" onPress={() => openUrl(article.url!)}
        style={({ pressed }) => [styles.row, { gap: 6, paddingTop: 12, alignSelf: 'flex-start', opacity: pressed ? 0.6 : 1 }]}>
        <Icon name="open-outline" size={15} color={c.accent} />
        <Txt style={{ fontSize: 13.5, fontWeight: '600', color: c.accent }}>
          {t('Otwórz na stronie źródła', 'Open original page')}
        </Txt>
      </Pressable>}
    </View>
  </ScrollView>;
}

export type ReaderSource =
  | { kind: 'feed'; feed: Feed; item: FeedItem }
  | { kind: 'web'; url: string; article: Article; error?: string };

export function FeedReader({ source, privateNote, close }: {
  source: ReaderSource;
  privateNote: boolean;
  close: () => void;
}) {
  const { c, t } = useUI();
  const web = source.kind === 'web';
  const [article, setArticle] = useState<Article | undefined>(() => web ? source.article : undefined);
  const [loading, setLoading] = useState(!web);
  const [error, setError] = useState<string | undefined>(() => web ? source.error : undefined);
  const [refreshCount, setRefreshCount] = useState(0);
  useBack(close);

  useEffect(() => {
    if (source.kind === 'web' && !refreshCount) return;
    let active = true;
    setLoading(true);
    setError(undefined);
    const load = async () => {
      if (source.kind === 'feed') return loadFeedArticle(source.feed, source.item, privateNote, refreshCount > 0);
      const result = await loadWebPreview(source.url, privateNote, true);
      if (result.kind === 'article') return result;
      throw new Error(result.kind === 'error' ? result.error : 'invalid');
    };
    void load().then(result => {
      if (!active) return;
      setArticle(result.article);
      setError(result.error);
      setLoading(false);
    }).catch(err => {
      if (!active) return;
      setError(errorCode(err));
      if (source.kind === 'feed') setArticle(undefined);
      setLoading(false);
    });
    return () => { active = false; };
  }, [source, privateNote, refreshCount]);

  const openLink = web ? source.url : article?.url || source.item.url || source.feed.siteUrl;
  const faviconBase = web ? source.url : source.feed.siteUrl || source.item.url;
  const feedIcon = (!web && source.feed.iconUrl) || (faviconBase ? faviconUrl({ kind: 'feed', url: faviconBase }) : undefined);
  const icon = web ? 'newspaper-outline' : 'logo-rss';
  const siteTitle = web ? article?.siteName || webParts(source.url)?.[2] : source.feed.title;
  const hasArticle = !!article && (article.blocks.length > 0 || !error);

  return <Layer>
    <View style={[styles.top, { paddingHorizontal: 10, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: c.line }]}>
      <Action icon="chevron-back" label={t('Wróć', 'Back')} onPress={close} color={c.accent} size={24} />
      <View style={[styles.center, { width: 26, height: 26, borderRadius: 8, backgroundColor: c.tint, overflow: 'hidden' }]}>
        {feedIcon
          ? <FeedImage url={feedIcon} privateNote={privateNote} style={{ width: 26, height: 26, borderRadius: 8 }}
              fallback={<Icon name={icon} size={14} color={c.accent} />} />
          : <Icon name={icon} size={14} color={c.accent} />}
      </View>
      <View style={styles.grow}>
        <Txt numberOfLines={1} style={{ fontSize: 13, fontWeight: '700' }}>{siteTitle}</Txt>
        <Txt muted numberOfLines={1} style={{ fontSize: 11 }}>{article?.title || (web ? source.article.title : source.item.title)}</Txt>
      </View>
      {loading
        ? <ActivityIndicator size="small" color={c.dim} style={{ width: 40 }} />
        : <Action icon="refresh-outline" label={t('Odśwież artykuł', 'Refresh article')} onPress={() => setRefreshCount(value => value + 1)}
            color={c.dim} size={18} />}
      {!!openLink && <Action icon="open-outline" label={t('Otwórz na stronie źródła', 'Open original page')}
        onPress={() => openUrl(openLink)} color={c.dim} size={18} style={{ marginLeft: -6 }} />}
    </View>
    {hasArticle && article ? <ReaderContent article={article} error={error} web={web} privateNote={privateNote} /> : loading ? (
      <View style={{ flex: 1, alignItems: 'center', paddingHorizontal: 22, paddingTop: 12 }}>
        <View style={{ width: '100%', maxWidth: 682, gap: 14 }}>
          <View style={{ height: 12, width: 96, borderRadius: 6, backgroundColor: c.wash }} />
          <View style={{ height: 32, borderRadius: 9, backgroundColor: c.wash }} />
          <View style={{ height: 32, width: '62%', borderRadius: 9, backgroundColor: c.wash }} />
          <View style={{ height: 250, borderRadius: 18, backgroundColor: c.wash }} />
          <View style={{ height: 12, borderRadius: 6, backgroundColor: c.wash }} />
          <View style={{ height: 12, borderRadius: 6, backgroundColor: c.wash }} />
          <View style={{ height: 12, width: '68%', borderRadius: 6, backgroundColor: c.wash }} />
          <View style={{ height: 12, borderRadius: 6, backgroundColor: c.wash }} />
          <View style={{ height: 12, width: '76%', borderRadius: 6, backgroundColor: c.wash }} />
        </View>
      </View>
    ) : (
      <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 28, gap: 14 }}>
        <Icon name="newspaper-outline" size={32} color={c.dim} />
        <Txt style={{ fontSize: 17, fontWeight: '700', textAlign: 'center' }}>{t('Nie udało się wczytać artykułu', 'Could not load article')}</Txt>
        <Txt muted style={{ fontSize: 13.5, lineHeight: 20, textAlign: 'center' }}>{errorMessage(error, t)}</Txt>
        {!!openLink && <Pressable accessibilityRole="link" onPress={() => openUrl(openLink)} hitSlop={8}
          style={[styles.row, { gap: 6 }]}>
          <Icon name="open-outline" size={15} color={c.accent} />
          <Txt style={{ fontSize: 14, fontWeight: '600', color: c.accent }}>{t('Otwórz w przeglądarce', 'Open in browser')}</Txt>
        </Pressable>}
        <Pressable accessibilityRole="button" onPress={() => setRefreshCount(value => value + 1)} hitSlop={8}>
          <Txt muted style={{ fontSize: 14, fontWeight: '600' }}>{t('Spróbuj ponownie', 'Try again')}</Txt>
        </Pressable>
      </View>
    )}
  </Layer>;
}
