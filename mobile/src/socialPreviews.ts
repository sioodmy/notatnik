import { webParts, type WebLink } from './noteLinks';

type Provider = 'X / Twitter' | 'Bluesky' | 'YouTube';
type PreviewSource = { provider: Provider; endpoint: string };
type Preview = { title: string; detail: string; image?: string };

export function socialPreviewSource(link: WebLink): PreviewSource | undefined {
  const parts = webParts(link.url);
  if (!parts || parts[1].toLowerCase() !== 'https' || (parts[3] && parts[3] !== ':443') ||
    /^https:\/\/[^/?#]*@/i.test(link.url)) return;
  const host = parts[2].toLowerCase().replace(/^(www|mobile)\./, '');
  const [, first, second, third, fourth] = (parts[4] ?? '').split('/');
  if (host === 'x.com' || host === 'twitter.com') {
    const id = second === 'status' ? third : first === 'i' && second === 'web' && third === 'status' ? fourth : '';
    if (/^\d{1,20}$/.test(id ?? '')) return { provider: 'X / Twitter', endpoint: `https://api.fxtwitter.com/2/status/${id}` };
  }
  if (host === 'bsky.app' && first === 'profile' && third === 'post' &&
    /^[a-z\d.:-]{1,253}$/i.test(second ?? '') && /^[a-z\d_-]{1,64}$/i.test(fourth ?? '')) {
    return { provider: 'Bluesky', endpoint: `https://api.fxbsky.app/2/status/${second}/${fourth}` };
  }
  if (host === 'youtube.com' || host === 'm.youtube.com' || host === 'youtu.be') {
    const query = link.url.split('#', 1)[0].split('?')[1] ?? '';
    const id = host === 'youtu.be' ? first
      : first === 'watch' ? /(?:^|&)v=([\w-]{11})(?:&|$)/.exec(query)?.[1]
      : ['shorts', 'live', 'embed'].includes(first) ? second : undefined;
    if (id && /^[\w-]{11}$/.test(id)) {
      return { provider: 'YouTube', endpoint: `https://www.youtube.com/oembed?url=https%3A%2F%2Fyoutu.be%2F${id}&format=json` };
    }
  }
}

const imageHosts: Record<Provider, string> = {
  'X / Twitter': 'pbs.twimg.com',
  'Bluesky': 'cdn.bsky.app',
  'YouTube': 'i.ytimg.com',
};

function mediaUrl(provider: Provider, value: unknown): string | undefined {
  if (typeof value !== 'string' || value.length > 4096 || /[\s\\]/u.test(value)) return;
  const origin = `https://${imageHosts[provider]}`;
  if (!value.startsWith(origin + '/')) return;
  if (provider === 'X / Twitter') return value.replace(/\?name=orig$/, '?name=medium');
  if (provider === 'Bluesky') return value.replace(origin + '/img/feed_fullsize/', origin + '/img/feed_thumbnail/');
  return value;
}

function trimmed(value: unknown, limit: number) {
  if (typeof value !== 'string') return '';
  const chars = Array.from(value.trim());
  return chars.length <= limit ? chars.join('') : chars.slice(0, limit).join('') + '…';
}

type PostMedia = { type?: string; url?: string; thumbnail_url?: string };
type Post = {
  type?: string;
  text?: string;
  author?: { name?: string; display_name?: string; screen_name?: string };
  media?: { photos?: PostMedia[]; videos?: PostMedia[]; external?: PostMedia };
  quote?: Post;
};

function postImage(provider: Provider, post?: Post) {
  const media = post?.media;
  const photos = Array.isArray(media?.photos) ? media.photos : [];
  const videos = Array.isArray(media?.videos) ? media.videos : [];
  return photos.map(photo => mediaUrl(provider, photo?.url)).find(Boolean)
    ?? videos.map(video => mediaUrl(provider, video?.thumbnail_url)).find(Boolean)
    ?? mediaUrl(provider, media?.external?.thumbnail_url);
}

export function readSocialPreview(provider: Provider, data: {
  status?: Post; title?: string; author_name?: string; thumbnail_url?: string;
}): Preview | undefined {
  if (!data || (provider !== 'YouTube' && data.status?.type !== 'status')) return;
  const post = data.status;
  const author = post?.author;
  const preview = provider === 'YouTube' ? {
    title: trimmed(data.title, 180),
    detail: trimmed(data.author_name, 100),
    image: mediaUrl(provider, data.thumbnail_url),
  } : {
    title: trimmed(author?.name || author?.display_name || author?.screen_name, 100),
    detail: trimmed(post?.text, 340),
    image: postImage(provider, post) ?? postImage(provider, post?.quote),
  };
  if (preview.title || preview.detail || preview.image) return preview;
}

const previews = new Map<string, { result: Promise<Preview | undefined>; expires: number }>();

export function loadSocialPreview(provider: Provider, endpoint: string) {
  const cached = previews.get(endpoint);
  if (cached && cached.expires > Date.now()) return cached.result;
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 5000);
  const entry = {
    expires: Date.now() + 30 * 60_000,
    result: fetch(endpoint, { signal: controller.signal, credentials: 'omit' })
      .then(async response => {
        if (!response.ok || Number(response.headers.get('content-length')) > 256 * 1024) return;
        const body = await response.text();
        if (body.length <= 256 * 1024) return readSocialPreview(provider, JSON.parse(body));
      })
      .catch(() => undefined)
      .then(preview => {
        if (!preview) entry.expires = Date.now() + 60_000;
        return preview;
      })
      .finally(() => clearTimeout(timeout)),
  };
  previews.delete(endpoint);
  previews.set(endpoint, entry);
  if (previews.size > 64) {
    const oldest = previews.keys().next().value;
    if (oldest) previews.delete(oldest);
  }
  return entry.result;
}
