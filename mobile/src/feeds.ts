import { Buffer } from 'buffer';
import { Directory, File, Paths } from 'expo-file-system';
import { useEffect, useState } from 'react';
import { extractArticle, mergeArticle, parseFeed } from './native';
import { normalizeFeedUrl, validatePublicUrl } from './noteLinks';

export type FeedSpan = {
  text: string;
  bold?: boolean;
  italic?: boolean;
  code?: boolean;
  href?: string;
};

export type ArticleBlock =
  | { type: 'paragraph'; spans: FeedSpan[] }
  | { type: 'heading'; level: number; spans: FeedSpan[] }
  | { type: 'quote'; spans: FeedSpan[] }
  | { type: 'list'; ordered: boolean; items: FeedSpan[][] }
  | { type: 'code'; text: string }
  | { type: 'image'; url: string; alt?: string; caption?: string; width?: number; height?: number }
  | { type: 'divider' };

export type FeedItem = {
  id: string;
  title: string;
  url?: string | null;
  published?: number | null;
  author?: string | null;
  summary?: string;
  imageUrl?: string | null;
  content?: ArticleBlock[];
  fullContent?: boolean;
  source?: string;
};

export type Feed = {
  title: string;
  description?: string;
  siteUrl?: string | null;
  iconUrl?: string | null;
  items: FeedItem[];
};

export type Article = {
  title: string;
  byline?: string | null;
  siteName?: string | null;
  published?: number | null;
  url?: string | null;
  heroImage?: string | null;
  excerpt?: string;
  blocks: ArticleBlock[];
  fromFeed?: boolean;
};

const FEED_TTL = 30 * 60_000;
const ARTICLE_TTL = 24 * 60 * 60_000;
const IMAGE_TTL = 14 * 24 * 60 * 60_000;
const MAX_FEED_BYTES = 2 * 1024 * 1024;
const MAX_ARTICLE_BYTES = 3 * 1024 * 1024;
const MAX_IMAGE_BYTES = 6 * 1024 * 1024;
const RETRY_COOLDOWN = 20_000;

const feedCacheDir = new Directory(Paths.cache, 'sputnik-feeds');
const imageCacheDir = new Directory(Paths.cache, 'sputnik-feed-images');
let pruned = false;

function ensureDir(dir: Directory) {
  try {
    dir.create({ idempotent: true, intermediates: true });
  } catch {
    // The OS may deny cache access while storage is full.
  }
}

function hashKey(prefix: string, value: string) {
  let a = 0x811c9dc5;
  let b = 0x9e3779b9;
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i);
    a = Math.imul(a ^ code, 0x01000193);
    b = Math.imul(b ^ code, 0x85ebca6b);
  }
  return `${prefix}-${(a >>> 0).toString(16).padStart(8, '0')}${(b >>> 0).toString(16).padStart(8, '0')}`;
}

function prune(dir: Directory, maxFiles: number, maxAge: number) {
  try {
    if (!dir.exists) return;
    const files = dir.list().filter((entry): entry is File => entry instanceof File);
    const now = Date.now();
    const sorted = files.sort((a, b) => (a.modificationTime ?? 0) - (b.modificationTime ?? 0));
    for (let i = 0; i < sorted.length; i++) {
      const file = sorted[i];
      const old = i < sorted.length - maxFiles || now - (file.modificationTime ?? now) > maxAge;
      if (old) file.delete();
    }
  } catch {
    // Cache eviction is best effort.
  }
}

function pruneOnce() {
  if (pruned) return;
  pruned = true;
  prune(feedCacheDir, 400, 30 * 24 * 60 * 60_000);
  prune(imageCacheDir, 250, IMAGE_TTL);
}

async function readCache<T>(prefix: string, url: string): Promise<{ fetchedAt: number; data: T } | undefined> {
  try {
    ensureDir(feedCacheDir);
    const file = new File(feedCacheDir, `${hashKey(prefix, url)}.json`);
    if (!file.exists) return undefined;
    const parsed = JSON.parse(await file.text());
    if (!parsed || typeof parsed.fetchedAt !== 'number' || !parsed.data) return undefined;
    return parsed as { fetchedAt: number; data: T };
  } catch {
    return undefined;
  }
}

function writeCache<T>(prefix: string, url: string, data: T, fetchedAt = Date.now()) {
  try {
    ensureDir(feedCacheDir);
    new File(feedCacheDir, `${hashKey(prefix, url)}.json`).write(JSON.stringify({ fetchedAt, data }));
  } catch {
    // Disk cache is an optimization; memory keeps working.
  }
}

export function errorCode(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) {
    if (error.name === 'AbortError') return 'timeout';
    const known = ['blocked', 'timeout', 'http', 'too-large', 'invalid', 'network', 'empty', 'feed-unsupported'];
    if (known.includes(error.message)) return error.message;
  }
  return 'network';
}

async function fetchLimited(
  url: string,
  accept: string,
  maxBytes: number,
): Promise<{ bytes: ArrayBuffer; contentType: string; finalUrl: string }> {
  const canonical = validatePublicUrl(url);
  if (!canonical) throw new Error('blocked');
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 12_000);
  try {
    let response: Response;
    try {
      response = await fetch(canonical, {
        headers: { Accept: accept },
        credentials: 'omit',
        signal: controller.signal,
      });
    } catch (error) {
      throw new Error(controller.signal.aborted || (error instanceof Error && error.name === 'AbortError') ? 'timeout' : 'network');
    }
    const finalUrl = validatePublicUrl(response.url || canonical);
    if (!finalUrl) throw new Error('blocked');
    if (!response.ok) throw new Error('http');
    const length = Number(response.headers.get('content-length'));
    if (Number.isFinite(length) && length > maxBytes) throw new Error('too-large');
    const bytes = await response.arrayBuffer();
    if (bytes.byteLength > maxBytes) throw new Error('too-large');
    return {
      bytes,
      contentType: response.headers.get('content-type') ?? '',
      finalUrl,
    };
  } finally {
    clearTimeout(timeout);
  }
}

async function fetchFeedData(canonical: string): Promise<Feed> {
  const response = await fetchLimited(
    canonical,
    'application/rss+xml, application/atom+xml, application/feed+json, application/json, application/xml, text/xml;q=0.9, */*;q=0.2',
    MAX_FEED_BYTES,
  );
  try {
    return await parseFeed(
      Buffer.from(response.bytes).toString('base64'),
      response.finalUrl,
      response.contentType,
    ) as Feed;
  } catch (error) {
    throw new Error(errorCode(error) === 'feed-unsupported' ? 'feed-unsupported' : 'invalid');
  }
}

export type FeedLoadState = {
  feed?: Feed;
  fetchedAt?: number;
  loading: boolean;
  error?: string;
  fromCache?: boolean;
  request: number;
  lastAttempt?: number;
};

const feedStates = new Map<string, FeedLoadState>();
const feedListeners = new Map<string, Set<() => void>>();
const privateFeedUrls = new Set<string>();
const imageMemory = new Map<string, string>();
const imageRequests = new Map<string, Promise<string | undefined>>();
let generation = 0;

function notify(url: string) {
  for (const listener of feedListeners.get(url) ?? []) listener();
}

function setState(url: string, state: FeedLoadState) {
  feedStates.set(url, state);
  notify(url);
}

export function clearFeedMemory() {
  generation++;
  feedStates.clear();
  privateFeedUrls.clear();
  imageMemory.clear();
  imageRequests.clear();
  for (const url of feedListeners.keys()) notify(url);
}

export function clearPrivateFeedMemory() {
  for (const url of Array.from(privateFeedUrls)) {
    feedStates.delete(url);
    notify(url);
  }
  privateFeedUrls.clear();
  imageMemory.clear();
}

export async function ensureFeed(url: string, privateNote: boolean, force = false) {
  pruneOnce();
  const canonical = normalizeFeedUrl(url);
  if (!canonical) {
    const previous = feedStates.get(url);
    setState(url, { ...(previous ?? { request: 0 }), loading: false, error: 'blocked', request: (previous?.request ?? 0) });
    return;
  }
  if (privateNote) privateFeedUrls.add(canonical);
  else privateFeedUrls.delete(canonical);
  const current = feedStates.get(canonical);
  if (current?.loading) return;
  const now = Date.now();
  if (!force) {
    if (current?.feed && current.fetchedAt && now - current.fetchedAt < FEED_TTL) return;
    if (current?.error && !current.feed && current.lastAttempt && now - current.lastAttempt < RETRY_COOLDOWN) return;
  }
  const request = (current?.request ?? 0) + 1;
  const started = generation;
  setState(canonical, {
    feed: current?.feed,
    fetchedAt: current?.fetchedAt,
    fromCache: current?.fromCache,
    loading: true,
    request,
    lastAttempt: now,
  });
  const cached = !privateNote ? await readCache<Feed>('feed', canonical) : undefined;
  if (started !== generation) return;
  if (cached && !force && Date.now() - cached.fetchedAt < FEED_TTL) {
    setState(canonical, {
      feed: cached.data,
      fetchedAt: cached.fetchedAt,
      loading: false,
      fromCache: true,
      request,
    });
    return;
  }
  const existingFeed = current?.feed ?? cached?.data;
  const existingAt = current?.fetchedAt ?? cached?.fetchedAt;
  try {
    const feed = await fetchFeedData(canonical);
    if (started !== generation) return;
    if (feedStates.get(canonical)?.request !== request) return;
    const fetchedAt = Date.now();
    setState(canonical, { feed, fetchedAt, loading: false, fromCache: false, request });
    if (!privateNote) writeCache('feed', canonical, feed, fetchedAt);
  } catch (error) {
    if (started !== generation) return;
    if (feedStates.get(canonical)?.request !== request) return;
    setState(canonical, {
      feed: existingFeed,
      fetchedAt: existingAt,
      loading: false,
      error: errorCode(error),
      fromCache: !!existingFeed,
      request,
      lastAttempt: Date.now(),
    });
  }
}

export function refreshFeed(url: string, privateNote: boolean) {
  void ensureFeed(url, privateNote, true);
}

export async function probeFeedUrl(url: string, privateNote: boolean): Promise<string | undefined> {
  const canonical = normalizeFeedUrl(url);
  if (!canonical) return undefined;
  try {
    const feed = await fetchFeedData(canonical);
    const fetchedAt = Date.now();
    if (privateNote) privateFeedUrls.add(canonical);
    const previous = feedStates.get(canonical);
    setState(canonical, { feed, fetchedAt, loading: false, fromCache: false, request: (previous?.request ?? 0) + 1 });
    if (!privateNote) writeCache('feed', canonical, feed, fetchedAt);
    return canonical;
  } catch {
    return undefined;
  }
}

export function useFeedState(url: string, privateNote: boolean) {
  const [state, setState] = useState<FeedLoadState>(() => feedStates.get(url) ?? { loading: false, request: 0 });
  useEffect(() => {
    const listener = () => setState(feedStates.get(url) ?? { loading: false, request: 0 });
    listener();
    const listeners = feedListeners.get(url) ?? new Set<() => void>();
    listeners.add(listener);
    feedListeners.set(url, listeners);
    void ensureFeed(url, privateNote);
    return () => {
      listeners.delete(listener);
      if (!listeners.size) feedListeners.delete(url);
    };
  }, [url, privateNote]);
  return state;
}

export function buildFeedArticle(feed: Feed, item: FeedItem): Article {
  return {
    title: item.title || 'Bez tytułu',
    byline: item.author ?? null,
    siteName: feed.title,
    published: item.published ?? null,
    url: item.url ?? null,
    heroImage: item.imageUrl ?? null,
    excerpt: item.summary ?? '',
    blocks: item.content ?? [],
    fromFeed: true,
  };
}

export async function loadFeedArticle(
  feed: Feed,
  item: FeedItem,
  privateNote: boolean,
  force = false,
): Promise<{ article: Article; error?: string }> {
  const fallback = buildFeedArticle(feed, item);
  if (item.fullContent && fallback.blocks.length) return { article: fallback };
  const url = item.url;
  if (!url) return { article: fallback, error: 'empty' };
  const cached = !privateNote ? await readCache<Article>('article', url) : undefined;
  if (cached && !force && Date.now() - cached.fetchedAt < ARTICLE_TTL) return { article: cached.data };
  try {
    const response = await fetchLimited(
      url,
      'text/html, application/xhtml+xml;q=0.9, text/plain;q=0.5, */*;q=0.2',
      MAX_ARTICLE_BYTES,
    );
    let extracted: Article;
    try {
      extracted = await extractArticle(
        Buffer.from(response.bytes).toString('base64'),
        response.finalUrl,
        response.contentType,
      ) as Article;
    } catch {
      throw new Error('invalid');
    }
    let merged: Article;
    try {
      merged = await mergeArticle(JSON.stringify(fallback), JSON.stringify(extracted)) as Article;
    } catch {
      merged = extracted.blocks.length ? { ...extracted, fromFeed: false } : fallback;
    }
    if (!privateNote) writeCache('article', url, merged);
    return { article: merged };
  } catch (error) {
    const code = errorCode(error);
    if (cached) return { article: cached.data, error: code };
    return { article: fallback, error: code };
  }
}

export async function loadFeedImage(url: string, privateNote: boolean): Promise<string | undefined> {
  pruneOnce();
  const canonical = validatePublicUrl(url);
  if (!canonical || /\.svg(?:\?|$)/i.test(canonical)) return undefined;
  const memory = imageMemory.get(canonical);
  if (memory) return memory;
  const pending = imageRequests.get(canonical);
  if (pending) return pending;
  const request = (async () => {
    const name = hashKey('img', canonical);
    if (!privateNote) {
      try {
        ensureDir(imageCacheDir);
        const file = new File(imageCacheDir, `${name}.img`);
        if (file.exists && Date.now() - (file.modificationTime ?? 0) < IMAGE_TTL) {
          imageMemory.set(canonical, file.uri);
          return file.uri;
        }
      } catch {
        // Fall through to network.
      }
    }
    try {
      const response = await fetchLimited(
        canonical,
        'image/avif,image/webp,image/png,image/jpeg,image/gif,image/*;q=0.8',
        MAX_IMAGE_BYTES,
      );
      const type = response.contentType.toLowerCase();
      if (type.startsWith('text/') || type.includes('html') || type.includes('svg')) return undefined;
      if (privateNote) {
        const uri = `data:${response.contentType || 'image/jpeg'};base64,${Buffer.from(response.bytes).toString('base64')}`;
        imageMemory.set(canonical, uri);
        return uri;
      }
      ensureDir(imageCacheDir);
      const file = new File(imageCacheDir, `${name}.img`);
      file.write(new Uint8Array(response.bytes));
      imageMemory.set(canonical, file.uri);
      return file.uri;
    } catch {
      return undefined;
    }
  })();
  imageRequests.set(canonical, request);
  try {
    return await request;
  } finally {
    imageRequests.delete(canonical);
    if (imageMemory.size > 120) {
      const oldest = imageMemory.keys().next().value;
      if (oldest) imageMemory.delete(oldest);
    }
  }
}

export function useFeedImage(url: string | null | undefined, privateNote: boolean) {
  const [uri, setUri] = useState<string | undefined>();
  useEffect(() => {
    let active = true;
    setUri(undefined);
    if (!url) return;
    void loadFeedImage(url, privateNote).then(result => {
      if (active) setUri(result);
    });
    return () => { active = false; };
  }, [url, privateNote]);
  return uri;
}
