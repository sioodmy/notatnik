import test from 'node:test';
import assert from 'node:assert/strict';
import { feedLink, linkMarkup, parseNoteLink } from '../src/noteLinks';
import { parseBlockLine, serializeBlock } from '../src/richText';

test('feed links round-trip through note markup and rich text', () => {
  const link = feedLink(' https://www.example.org/rss.xml#top ');
  assert.deepEqual(link, { kind: 'feed', url: 'https://www.example.org/rss.xml' });
  assert.equal(linkMarkup(link!), '@^<feed|https://www.example.org/rss.xml>');
  assert.deepEqual(parseNoteLink(linkMarkup(link!)), { link, length: linkMarkup(link!).length });

  const compact = { kind: 'feed' as const, url: 'https://example.com/feed', compact: true };
  assert.equal(linkMarkup(compact), '@^<feed-chip|https://example.com/feed>');
  assert.deepEqual(parseNoteLink(linkMarkup(compact))?.link, compact);

  const block = parseBlockLine(linkMarkup(link!));
  assert.equal(block.type, 'text');
  assert.equal(serializeBlock(block), linkMarkup(link!));
});

test('feed and public URL validation blocks local and unsafe addresses', () => {
  assert.equal(feedLink('https://example.com')?.url, 'https://example.com/');
  assert.equal(feedLink('https://example.com/feed?format=rss')?.url, 'https://example.com/feed?format=rss');
  assert.equal(feedLink('http://127.0.0.1/feed'), undefined);
  assert.equal(feedLink('http://localhost/feed'), undefined);
  assert.equal(feedLink('http://[::1]/feed'), undefined);
  assert.equal(feedLink('https://user:pass@example.com/feed'), undefined);
  assert.equal(feedLink('file:///etc/passwd'), undefined);
  assert.equal(feedLink('https://example.com:0/feed'), undefined);
});
