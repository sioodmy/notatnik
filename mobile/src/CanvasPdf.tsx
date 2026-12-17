import { useEffect, useRef, useState } from 'react';
import { Image, View } from 'react-native';
import { canvasNative } from './canvasNative';
import type { Point } from './canvasScene';
import { renderPdfPage } from './native';
import { Action, Button, Sheet, Txt, styles, useUI } from './ui';

type Page = Awaited<ReturnType<typeof renderPdfPage>>;
export type CanvasImage = { data: string; width: number; height: number; mime: string };

export function CanvasPdf({ pdf, close, insert }: {
  pdf: string; close: () => void; insert: (image: CanvasImage, marker: boolean) => void;
}) {
  const { c, t } = useUI();
  const [page, setPage] = useState(0);
  const [paper, setPaper] = useState<Page>();
  const [width, setWidth] = useState(0);
  const [error, setError] = useState(false);
  const [saving, setSaving] = useState(false);
  const [rectangle, setRectangle] = useState<number[]>();
  const origin = useRef<Point | undefined>(undefined);

  useEffect(() => {
    let active = true;
    setPaper(undefined);
    setRectangle(undefined);
    setError(false);
    renderPdfPage(pdf, page, 1400).then(image => { if (active) setPaper(image); })
      .catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, [pdf, page]);

  const w = Math.min(width, paper ? 460 * paper.width / paper.height : width);
  const h = paper ? w * paper.height / paper.width : 0;
  const point = (x: number, y: number): Point => [Math.max(0, Math.min(1, x / w)), Math.max(0, Math.min(1, y / h))];

  const add = async (marker: boolean) => {
    if (!paper || saving) return;
    setSaving(true);
    try {
      const result = rectangle ? await canvasNative().canvasCrop(paper.data, rectangle) : paper;
      insert({ ...result, mime: 'image/jpeg' }, marker);
    } catch {
      setError(true);
    } finally {
      setSaving(false);
    }
  };

  return <Sheet title="PDF" close={close} footer={paper && <View style={[styles.row, { flexWrap: 'wrap' }]}>
    <Button label={rectangle ? t('Wstaw wycinek', 'Insert crop') : t('Wstaw stronę', 'Insert page')}
      disabled={saving} onPress={() => void add(false)} />
    <Button label={t('Wstaw ze znacznikiem', 'Insert with marker')} disabled={saving} onPress={() => void add(true)} />
  </View>}>
    <View style={styles.row}>
      <Action icon="chevron-back" label={t('Poprzednia strona', 'Previous page')} disabled={page === 0 || !paper}
        onPress={() => setPage(current => current - 1)} />
      <Txt>{page + 1} / {paper?.pageCount ?? '…'}</Txt>
      <Action icon="chevron-forward" label={t('Następna strona', 'Next page')} disabled={!paper || page + 1 >= paper.pageCount}
        onPress={() => setPage(current => current + 1)} />
      {rectangle && <Button quiet label={t('Cała strona', 'Full page')} onPress={() => setRectangle(undefined)} />}
    </View>
    {error && <Txt style={{ color: c.accent }}>{t('Nie udało się odczytać PDF.', 'Could not open the PDF.')}</Txt>}
    <View onLayout={e => setWidth(e.nativeEvent.layout.width)} style={{ alignItems: 'center' }}>
      {paper && w > 0 && <View style={{ width: w, height: h }}
        onStartShouldSetResponder={() => true}
        onResponderGrant={e => {
          origin.current = point(e.nativeEvent.locationX, e.nativeEvent.locationY);
          setRectangle(undefined);
        }}
        onResponderMove={e => {
          if (!origin.current) return;
          const [x, y] = origin.current;
          const [xx, yy] = point(e.nativeEvent.locationX, e.nativeEvent.locationY);
          const ww = Math.abs(xx - x), hh = Math.abs(yy - y);
          setRectangle(ww > 0.01 && hh > 0.01 ? [Math.min(x, xx), Math.min(y, yy), ww, hh] : undefined);
        }}
        onResponderRelease={() => { origin.current = undefined; }}
        onResponderTerminate={() => { origin.current = undefined; setRectangle(undefined); }}>
        <View pointerEvents="none">
          <Image source={{ uri: `data:image/jpeg;base64,${paper.data}` }} style={{ width: w, height: h }} />
          {rectangle && <View style={{ position: 'absolute', left: w * rectangle[0], top: h * rectangle[1],
            width: w * rectangle[2], height: h * rectangle[3], borderColor: c.accent, borderWidth: 2 }} />}
        </View>
      </View>}
    </View>
  </Sheet>;
}
