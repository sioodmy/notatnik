import { webParts } from './noteLinks';

export function domainOf(url: string) {
  const host = webParts(url)?.[2] ?? '';
  return host.toLowerCase().replace(/^www\./, '');
}

export function formatFeedDate(ms: number, language: 'pl' | 'en') {
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return '';
  if (language === 'en') {
    return date.toLocaleDateString('en-US', { month: 'long', day: 'numeric', year: 'numeric' });
  }
  return date.toLocaleDateString('pl-PL', { month: 'long', day: 'numeric', year: 'numeric' });
}

export function relativeTime(ms: number, language: 'pl' | 'en') {
  const seconds = Math.max(0, Math.floor((Date.now() - ms) / 1000));
  if (seconds < 60) return language === 'en' ? 'just now' : 'teraz';
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return language === 'en' ? `${minutes} min ago` : `${minutes} min temu`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return language === 'en' ? `${hours} h ago` : `${hours} godz. temu`;
  const days = Math.floor(hours / 24);
  if (days < 7) {
    if (language === 'en') return `${days} d ago`;
    return days === 1 ? 'wczoraj' : `${days} dni temu`;
  }
  return formatFeedDate(ms, language);
}
