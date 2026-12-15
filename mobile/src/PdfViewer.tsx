import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Alert,
  Image,
  ScrollView,
  StyleSheet,
  TextInput,
  useWindowDimensions,
  View,
  VirtualizedList,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { sharePdf } from './files';
import type { Media } from './model';
import { renderPdfPage, type RenderedPdfPage } from './native';
import { Action, Button, Icon, Sheet, Txt, styles, useBack, useUI } from './ui';
import { appearance } from './themes';

type PageCacheEntry = RenderedPdfPage & { widthPx: number };

const PdfPageRow = memo(function PdfPageRow({
  pageIndex,
  base64Pdf,
  pageWidth,
  renderWidthPx,
  cached,
  onRendered,
}: {
  pageIndex: number;
  base64Pdf: string;
  pageWidth: number;
  renderWidthPx: number;
  cached?: PageCacheEntry;
  onRendered: (pageIndex: number, entry: PageCacheEntry) => void;
}) {
  const { t } = useUI();
  const [error, setError] = useState(false);

  useEffect(() => {
    if (cached && cached.widthPx >= renderWidthPx) return;
    let alive = true;
    setError(false);
    renderPdfPage(base64Pdf, pageIndex, renderWidthPx)
      .then(res => {
        if (alive) onRendered(pageIndex, { ...res, widthPx: renderWidthPx });
      })
      .catch(() => {
        if (alive) setError(true);
      });
    return () => {
      alive = false;
    };
  }, [base64Pdf, pageIndex, renderWidthPx, cached, onRendered]);

  const height = cached ? Math.round((pageWidth * cached.height) / Math.max(1, cached.width)) : Math.round(pageWidth * 1.414);

  return (
    <View style={{ width: pageWidth, paddingVertical: 6, alignItems: 'center' }}>
      <View
        style={{
          width: pageWidth - 16,
          height,
          borderRadius: 8,
          overflow: 'hidden',
          backgroundColor: '#ffffff',
          alignItems: 'center',
          justifyContent: 'center',
          shadowColor: '#000',
          shadowOpacity: 0.22,
          shadowRadius: 10,
          shadowOffset: { width: 0, height: 3 },
          elevation: 3,
        }}>
        {cached ? (
          <Image
            accessible
            accessibilityLabel={`${t('Strona', 'Page')} ${pageIndex + 1}`}
            source={{ uri: `data:image/jpeg;base64,${cached.data}` }}
            resizeMode="contain"
            style={{ width: '100%', height: '100%' }}
          />
        ) : error ? (
          <Txt muted>{t('Nie można wyrenderować strony', 'Could not render page')}</Txt>
        ) : (
          <ActivityIndicator color="#74747b" />
        )}
      </View>
    </View>
  );
});

export function PdfViewer({
  pdf,
  initialPage = 1,
  close,
}: {
  pdf: Media;
  initialPage?: number;
  close: () => void;
}) {
  const { t, c } = useUI();
  const { top, bottom } = useSafeAreaInsets();
  const { width } = useWindowDimensions();
  const file = pdf.files[0];

  const extractedPages = useMemo(() => (pdf.text ? pdf.text.split('\u000c') : []), [pdf.text]);
  const [pageCount, setPageCount] = useState(() => Math.max(1, pdf.pages ?? extractedPages.length ?? 1));
  const [currentPage, setCurrentPage] = useState(() => Math.max(1, Math.min(pageCount, initialPage)));
  const [zoom, setZoom] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [hitIdx, setHitIdx] = useState(0);
  const [showText, setShowText] = useState(false);
  const [cache, setCache] = useState<Record<number, PageCacheEntry>>({});
  const listRef = useRef<VirtualizedList<number>>(null);

  useBack(() => {
    if (showText) setShowText(false);
    else if (searchOpen) setSearchOpen(false);
    else close();
  });

  const pageWidth = zoom ? Math.round(width * 1.85) : width;
  const renderWidthPx = Math.min(2000, Math.round(pageWidth * 2));
  const estimatedRowH = Math.round(pageWidth * 1.414) + 12;

  const hits = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return [];
    const out: { page: number; snippet: string }[] = [];
    extractedPages.forEach((txt, i) => {
      const pos = txt.toLowerCase().indexOf(q);
      if (pos !== -1) {
        const start = Math.max(0, pos - 30);
        const end = Math.min(txt.length, pos + q.length + 50);
        out.push({ page: i + 1, snippet: txt.slice(start, end).replace(/\s+/g, ' ') });
      }
    });
    return out;
  }, [extractedPages, query]);

  const jumpToPage = useCallback((page1: number) => {
    const clamped = Math.max(1, Math.min(pageCount, page1));
    setCurrentPage(clamped);
    listRef.current?.scrollToIndex({ index: clamped - 1, animated: true, viewPosition: 0 });
  }, [pageCount]);

  useEffect(() => {
    setHitIdx(0);
    if (hits.length > 0) jumpToPage(hits[0].page);
  }, [hits, jumpToPage]);

  const onRendered = useCallback((pageIndex: number, entry: PageCacheEntry) => {
    if (entry.pageCount > 0) setPageCount(prev => Math.max(prev, entry.pageCount));
    setCache(prev => {
      const next: Record<number, PageCacheEntry> = { ...prev, [pageIndex]: entry };
      const keys = Object.keys(next).map(Number);
      if (keys.length > 14) {
        for (const k of keys) {
          if (Math.abs(k - pageIndex) > 5) delete next[k];
        }
      }
      return next;
    });
  }, []);

  if (!file) return null;

  const pageText = extractedPages[currentPage - 1]?.trim() || '';

  return (
    <View style={[StyleSheet.absoluteFill, { backgroundColor: '#141416', paddingTop: top, paddingBottom: bottom }]}>
      {/* Top Apple QuickLook-style toolbar */}
      <View style={[styles.row, { paddingHorizontal: 10, paddingVertical: 8, gap: 4, backgroundColor: '#1c1c1f', borderBottomWidth: StyleSheet.hairlineWidth, borderColor: '#2e2e33' }]}>
        <Action icon="close" color="#f5f5f7" label={t('Zamknij', 'Close')} onPress={close} />
        <View style={styles.grow}>
          <Txt numberOfLines={1} style={{ color: '#f5f5f7', fontWeight: '600', fontSize: 15 }}>
            {pdf.title || t('Dokument PDF', 'PDF document')}
          </Txt>
          <Txt style={{ color: '#9c9ca6', fontSize: 12, fontVariant: ['tabular-nums'] }}>
            {t('Strona', 'Page')} {currentPage} / {pageCount}
          </Txt>
        </View>
        <Action
          icon="search-outline"
          color={searchOpen ? appearance('dark').palette.accent : '#f5f5f7'}
          label={t('Szukaj w PDF', 'Search PDF')}
          onPress={() => setSearchOpen(v => !v)}
        />
        <Action
          icon="document-text-outline"
          color={showText ? appearance('dark').palette.accent : '#f5f5f7'}
          label={t('Tekst strony', 'Page text')}
          onPress={() => setShowText(true)}
        />
        <Action
          icon={zoom ? 'contract-outline' : 'expand-outline'}
          color="#f5f5f7"
          label={zoom ? t('Dopasuj', 'Fit') : t('Powiększ', 'Zoom')}
          onPress={() => setZoom(v => !v)}
        />
        <Action
          icon="share-outline"
          color="#f5f5f7"
          label={t('Udostępnij PDF', 'Share PDF')}
          onPress={() => void sharePdf(pdf.title || 'Dokument', file).catch(() => Alert.alert('PDF', t('Nie udało się udostępnić pliku.', 'Could not share file.')))}
        />
      </View>

      {/* In-PDF search strip */}
      {searchOpen && (
        <View style={[styles.row, { paddingHorizontal: 12, paddingVertical: 8, gap: 8, backgroundColor: '#1c1c1f', borderBottomWidth: StyleSheet.hairlineWidth, borderColor: '#2e2e33' }]}>
          <Icon name="search-outline" size={18} color="#9c9ca6" />
          <TextInput
            value={query}
            onChangeText={setQuery}
            autoFocus
            placeholder={t('Szukaj w dokumencie…', 'Search document…')}
            placeholderTextColor="#7a7a84"
            style={[styles.grow, { color: '#fff', fontSize: 15, paddingVertical: 4 }]}
          />
          {!!query.trim() && (
            <Txt style={{ color: '#9c9ca6', fontSize: 12, fontVariant: ['tabular-nums'] }}>
              {hits.length ? `${hitIdx + 1}/${hits.length}` : '0'}
            </Txt>
          )}
          {hits.length > 1 && (
            <>
              <Action
                icon="chevron-up"
                color="#f5f5f7"
                label={t('Poprzedni wynik', 'Previous match')}
                onPress={() => {
                  const next = (hitIdx + hits.length - 1) % hits.length;
                  setHitIdx(next);
                  jumpToPage(hits[next].page);
                }}
              />
              <Action
                icon="chevron-down"
                color="#f5f5f7"
                label={t('Następny wynik', 'Next match')}
                onPress={() => {
                  const next = (hitIdx + 1) % hits.length;
                  setHitIdx(next);
                  jumpToPage(hits[next].page);
                }}
              />
            </>
          )}
        </View>
      )}

      {/* Multi-page native rendered PDF viewport */}
      <ScrollView horizontal scrollEnabled={zoom} style={styles.grow} contentContainerStyle={{ alignItems: 'stretch' }}>
        <VirtualizedList<number>
          ref={listRef}
          key={pageWidth}
          data={Array.from({ length: pageCount }, (_, i) => i)}
          style={{ width: pageWidth }}
          initialScrollIndex={Math.max(0, Math.min(pageCount - 1, initialPage - 1))}
          getItem={(d: number[], i: number) => d[i]}
          getItemCount={(d: number[]) => d.length}
          keyExtractor={i => String(i)}
          initialNumToRender={3}
          maxToRenderPerBatch={2}
          windowSize={5}
          getItemLayout={(_, i) => ({ length: estimatedRowH, offset: estimatedRowH * i, index: i })}
          onScroll={e => {
            const p = Math.max(1, Math.min(pageCount, Math.floor(e.nativeEvent.contentOffset.y / estimatedRowH) + 1));
            if (p !== currentPage) setCurrentPage(p);
          }}
          scrollEventThrottle={120}
          renderItem={({ item }) => (
            <PdfPageRow
              pageIndex={item}
              base64Pdf={file.data}
              pageWidth={pageWidth}
              renderWidthPx={renderWidthPx}
              cached={cache[item]}
              onRendered={onRendered}
            />
          )}
        />
      </ScrollView>

      {/* Bottom page navigation bar */}
      {pageCount > 1 && (
        <View style={[styles.row, styles.center, { paddingVertical: 8, gap: 22, backgroundColor: '#1c1c1f', borderTopWidth: StyleSheet.hairlineWidth, borderColor: '#2e2e33' }]}>
          <Action icon="chevron-back" color="#f5f5f7" disabled={currentPage <= 1} label={t('Poprzednia', 'Previous')} onPress={() => jumpToPage(currentPage - 1)} />
          <Txt style={{ color: '#f5f5f7', fontVariant: ['tabular-nums'], fontSize: 13 }}>{currentPage} / {pageCount}</Txt>
          <Action icon="chevron-forward" color="#f5f5f7" disabled={currentPage >= pageCount} label={t('Następna', 'Next')} onPress={() => jumpToPage(currentPage + 1)} />
        </View>
      )}

      {/* Extracted text drawer */}
      {showText && (
        <Sheet title={`${t('Tekst · str.', 'Text · p.')} ${currentPage}`} close={() => setShowText(false)}>
          <ScrollView style={{ maxHeight: 360 }}>
            <Txt selectable style={{ fontSize: 15, lineHeight: 23, color: pageText ? c.ink : c.dim }}>
              {pageText || t('Brak warstwy tekstowej na tej stronie (np. skan).', 'No embedded text on this page (e.g. scanned page).')}
            </Txt>
          </ScrollView>
          <Button label={t('Zamknij', 'Close')} onPress={() => setShowText(false)} />
        </Sheet>
      )}
    </View>
  );
}
