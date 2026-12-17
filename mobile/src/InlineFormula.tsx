import { useEffect, useState } from 'react';
import { Pressable, Text, useWindowDimensions, View } from 'react-native';
import { SvgXml } from 'react-native-svg';
import { maxFormulaBytes } from './formulaMarkup';
import { execute } from './native';
import { Button, Field, Sheet, Txt, useUI } from './ui';

type Formula = { svg: string; width: number; height: number };

function useFormula(source: string, color: string, delay = 0) {
  const [result, setResult] = useState<{ source: string; color: string; formula: Formula | null }>();
  useEffect(() => {
    if (!source.trim()) return;
    let active = true;
    const timer = setTimeout(() => {
      execute({ op: 'renderInlineMath', source, color: parseInt(color.slice(1, 7), 16) })
        .then((formula: Formula | null) => { if (active) setResult({ source, color, formula }); })
        .catch(() => { if (active) setResult({ source, color, formula: null }); });
    }, delay);
    return () => { active = false; clearTimeout(timer); };
  }, [source, color, delay]);
  return result?.source === source && result.color === color ? result.formula : undefined;
}

function fit(formula: Formula, width: number, scale: number) {
  const ratio = Math.min(scale, width / formula.width);
  return { width: Math.ceil(formula.width * ratio), height: Math.ceil(formula.height * ratio) };
}

export function InlineFormula({ source, color, width, onPress }: {
  source: string;
  color: string;
  width: number;
  onPress?: () => void;
}) {
  const { fontScale } = useWindowDimensions();
  const formula = useFormula(source, color);
  if (!formula || width <= 0) {
    return <Text onPress={onPress ? e => { e.stopPropagation(); onPress(); } : undefined}>{source}</Text>;
  }
  const fitted = fit(formula, width, fontScale);
  return <Pressable disabled={!onPress} accessibilityLabel={source} accessibilityRole={onPress ? 'button' : 'image'}
    onPress={onPress ? e => { e.stopPropagation(); onPress(); } : undefined} style={fitted}>
    <SvgXml xml={formula.svg} {...fitted} accessible={false} />
  </Pressable>;
}

export function FormulaSheet({ initial, apply, close }: {
  initial?: string;
  apply: (source: string) => void;
  close: () => void;
}) {
  const { c, t } = useUI();
  const [source, setSource] = useState(initial ?? '');
  const [width, setWidth] = useState(0);
  const formula = useFormula(source, c.ink, 100);
  return <Sheet title={t('Wzór', 'Formula')} close={close} footer={
    <Button solid disabled={!formula} label={initial === undefined ? t('Wstaw', 'Insert') : t('Zapisz', 'Save')}
      onPress={() => { if (formula) apply(source); }} />
  }>
    <Field autoFocus autoCorrect={false} autoCapitalize="none" maxLength={maxFormulaBytes}
      accessibilityLabel={t('Wyrażenie matematyczne', 'Math expression')}
      placeholder="(x^2 + 1)/sqrt(x)" value={source} onChangeText={setSource}
      onSubmitEditing={() => { if (formula) apply(source); }} />
    <View onLayout={e => setWidth(e.nativeEvent.layout.width - 16)}
      style={{ minHeight: 52, padding: 8, alignItems: 'center', justifyContent: 'center', borderRadius: 12, backgroundColor: c.wash }}>
      {formula && width > 0 && <SvgXml xml={formula.svg} {...fit(formula, width, 1.3)} accessibilityLabel={source} />}
      {formula === null && <Txt style={{ color: c.accent }}>{t('Sprawdź zapis wyrażenia.', 'Check the expression syntax.')}</Txt>}
    </View>
  </Sheet>;
}
