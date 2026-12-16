import { Linking, Pressable, StyleSheet, View } from 'react-native';
import { FeedImage } from './FeedImage';
import { domainOf, relativeTime } from './feedFormat';
import { refreshFeed, useFeedState, type Feed, type FeedItem } from './feeds';
import { faviconUrl, type FeedLink } from './noteLinks';
import { Action, Icon, Txt, styles, useUI } from './ui';

function FeedIcon({ link, iconUrl, privateNote }: { link: FeedLink; iconUrl?: string | null; privateNote: boolean }) {
  const { c } = useUI();
  return <View style={[styles.center, { width: 32, height: 32, borderRadius: 9, backgroundColor: c.tint, overflow: 'hidden' }]}>
    <FeedImage
      url={iconUrl || faviconUrl(link)}
      privateNote={privateNote}
      style={{ width: 32, height: 32, borderRadius: 9 }}
      fallback={<Icon name="logo-rss" size={16} color={c.accent} />}
    />
  </View>;
}

function ItemMeta({ item, language }: { item: FeedItem; language: 'pl' | 'en' }) {
  const parts: string[] = [];
  if (item.author?.trim()) parts.push(item.author.trim());
  if (item.published) parts.push(relativeTime(item.published, language));
  if (!parts.length) return null;
  return <Txt muted numberOfLines={1} style={{ fontSize: 11.5 }}>{parts.join(' · ')}</Txt>;
}

function openSource(url: string) {
  void Linking.openURL(url).catch(() => {});
}

export function FeedWidget({ link, privateNote, open, collapse }: {
  link: FeedLink;
  privateNote: boolean;
  open: (feed: Feed, item: FeedItem) => void;
  collapse?: () => void;
}) {
  const { c, t, language } = useUI();
  const state = useFeedState(link.url, privateNote);
  const feed = state.feed;
  const loading = state.loading;
  const error = state.error;
  const fetchedAt = state.fetchedAt;
  const title = feed?.title?.trim() || domainOf(link.url) || link.url;
  const domain = (feed?.siteUrl && domainOf(feed.siteUrl)) || domainOf(link.url);
  const sourceUrl = feed?.siteUrl || link.url;

  const errorMessage = (() => {
    switch (error) {
      case 'blocked': return t('Ten adres jest niedostępny dla lokalnego czytnika.', 'This address is not available to the local reader.');
      case 'timeout': return t('Kanał nie odpowiedział na czas.', 'The feed timed out.');
      case 'http': return t('Kanał zwrócił błąd.', 'The feed returned an error.');
      case 'feed-unsupported': return t('Zaktualizuj aplikację, aby wczytać kanały.', 'Update the app to load feeds.');
      default: return t('Nie udało się wczytać kanału.', 'Could not load this feed.');
    }
  })();

  const status = loading
    ? t('Odświeżanie…', 'Refreshing…')
    : error && !feed
      ? ''
      : error && feed
        ? `${t('Offline', 'Offline')}${fetchedAt ? ` · ${relativeTime(fetchedAt, language)}` : ''}`
        : fetchedAt
          ? `${t('Zaktualizowano', 'Updated')} ${relativeTime(fetchedAt, language)}`
          : '';

  return <View style={{
    width: '100%', maxWidth: 460, alignSelf: 'flex-start', marginTop: 6, marginBottom: 8,
    padding: 12, gap: 10, borderRadius: 16, backgroundColor: c.sheet,
    borderWidth: StyleSheet.hairlineWidth, borderColor: c.line,
  }}>
    <View style={[styles.row, { gap: 10 }]}>
      <FeedIcon link={link} iconUrl={feed?.iconUrl} privateNote={privateNote} />
      <View style={styles.grow}>
        <Txt numberOfLines={1} style={{ fontSize: 14, fontWeight: '700', letterSpacing: -0.3 }}>{title}</Txt>
        <Txt muted numberOfLines={1} style={{ fontSize: 11.5 }}>{domain}</Txt>
      </View>
      <Action icon="refresh-outline" label={t('Odśwież kanał', 'Refresh feed')}
        onPress={() => refreshFeed(link.url, privateNote)} size={15} color={c.dim}
        style={{ width: 32, height: 32 }} />
      <Action icon="open-outline" label={t('Otwórz stronę źródła', 'Open source page')}
        onPress={() => openSource(sourceUrl)} size={15} color={c.dim}
        style={{ width: 32, height: 32, marginLeft: -6 }} />
      {collapse && <Action icon="contract-outline" label={t('Zwiń do chipa', 'Collapse to chip')}
        onPress={collapse} size={16} color={c.dim}
        style={{ width: 32, height: 32, marginLeft: -6 }} />}
    </View>

    {feed ? <>
      {feed.items.slice(0, 5).map((item, index) => index === 0 ? (
        <Pressable key={`${item.id}:${index}`} accessibilityRole="button" accessibilityLabel={item.title}
          onPress={() => open(feed, item)} style={({ pressed }) => ({ gap: 7, opacity: pressed ? 0.72 : 1 })}>
          {!!item.imageUrl && <FeedImage url={item.imageUrl} privateNote={privateNote}
            style={{ width: '100%', aspectRatio: 16 / 9, borderRadius: 10 }} />}
          <Txt numberOfLines={2} style={{ fontSize: 15.5, lineHeight: 21, fontWeight: '700', letterSpacing: -0.35 }}>
            {item.title}
          </Txt>
          {!!item.summary?.trim() && <Txt muted numberOfLines={2} style={{ fontSize: 13, lineHeight: 19 }}>
            {item.summary}
          </Txt>}
          <ItemMeta item={item} language={language} />
        </Pressable>
      ) : (
        <View key={`${item.id}:${index}`} style={{ gap: 10 }}>
          <View style={{ height: StyleSheet.hairlineWidth, backgroundColor: c.line }} />
          <Pressable accessibilityRole="button" accessibilityLabel={item.title}
            onPress={() => open(feed, item)}
            style={({ pressed }) => [styles.row, { alignItems: 'flex-start', gap: 10, paddingVertical: 2, opacity: pressed ? 0.65 : 1 }]}>
            <View style={styles.grow}>
              <Txt numberOfLines={2} style={{ fontSize: 14, lineHeight: 19, fontWeight: '600', letterSpacing: -0.28 }}>
                {item.title}
              </Txt>
              <View style={{ height: 4 }} />
              <ItemMeta item={item} language={language} />
            </View>
            {!!item.imageUrl && <FeedImage url={item.imageUrl} privateNote={privateNote}
              style={{ width: 58, height: 58, borderRadius: 8 }} />}
          </Pressable>
        </View>
      ))}
      {!!status && <Txt muted style={{ fontSize: 11 }}>{status}</Txt>}
    </> : loading ? (
      <View style={{ gap: 8 }}>
        <View style={{ height: 126, borderRadius: 11, backgroundColor: c.wash }} />
        <View style={{ height: 12, width: '72%', borderRadius: 6, backgroundColor: c.wash }} />
        <View style={{ height: 10, width: '52%', borderRadius: 5, backgroundColor: c.wash }} />
        <View style={[styles.row, { gap: 10 }]}>
          <View style={{ width: 42, height: 42, borderRadius: 9, backgroundColor: c.wash }} />
          <View style={[styles.grow, { gap: 6 }]}>
            <View style={{ height: 10, borderRadius: 5, backgroundColor: c.wash }} />
            <View style={{ height: 10, width: '55%', borderRadius: 5, backgroundColor: c.wash }} />
          </View>
        </View>
      </View>
    ) : (
      <View style={{ gap: 8, alignItems: 'flex-start' }}>
        <Txt muted style={{ fontSize: 13, lineHeight: 19 }}>{errorMessage}</Txt>
        <Pressable accessibilityRole="button" onPress={() => refreshFeed(link.url, privateNote)} hitSlop={6}>
          <Txt style={{ fontSize: 12.5, fontWeight: '600', color: c.accent }}>
            {t('Spróbuj ponownie', 'Try again')}
          </Txt>
        </Pressable>
      </View>
    )}
  </View>;
}
