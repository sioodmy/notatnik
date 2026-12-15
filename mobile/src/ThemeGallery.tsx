import { LinearGradient } from 'expo-linear-gradient';
import { ActivityIndicator, Pressable, StyleSheet, View, useWindowDimensions } from 'react-native';
import { themeFamilies, type ThemeVariant } from './themes';
import { Icon, Sheet, Txt, styles, useUI } from './ui';

export function ThemeGallery({ back, close, choose, busy }: {
  back: () => void; close: () => void; choose: (theme: string) => void; busy: boolean;
}) {
  const { c, theme, t } = useUI();
  const { width, fontScale } = useWindowDimensions();
  const columns = fontScale >= 1.5 || width < 280 ? 1 : width >= 540 ? 4 : width >= 390 ? 3 : 2;
  const rows = Array.from({ length: Math.ceil(themeFamilies.length / columns) }, (_, index) =>
    themeFamilies.slice(index * columns, (index + 1) * columns));

  return <Sheet title={t('Motywy', 'Themes')} back={back} close={close}
    actions={busy && <ActivityIndicator color={c.accent} accessibilityLabel={t('Zapisywanie motywu', 'Saving theme')} />}>
    {rows.map(families => <View key={families[0].light.id} style={galleryStyles.row}>
      {families.map(family => {
        const name = t(family.pl, family.en);
        const selected = theme === family.light.id || theme === family.dark.id;
        return <View key={family.light.id} style={[galleryStyles.card, {
          backgroundColor: c.paper, borderColor: selected ? c.accent : c.line,
        }]}>
          <View style={galleryStyles.samples}>
            <Swatch name={name} palette={family.light} dark={false} choose={choose} busy={busy} />
            <Swatch name={name} palette={family.dark} dark choose={choose} busy={busy} />
          </View>
          <View style={styles.row}>
            <Txt style={{ flex: 1, fontWeight: '600', fontSize: 12 }}>{name}</Txt>
            {selected && <Icon name="checkmark" size={13} color={c.accent} />}
          </View>
        </View>;
      })}
      {Array.from({ length: columns - families.length }, (_, index) =>
        <View key={index} style={styles.grow} />)}
    </View>)}
  </Sheet>;
}

function Swatch({ name, palette, dark, busy, choose }: {
  name: string; palette: ThemeVariant; dark: boolean; busy: boolean; choose: (theme: string) => void;
}) {
  const { c, theme, t } = useUI();
  const selected = palette.id === theme;
  return <Pressable
    accessibilityRole="button"
    accessibilityLabel={`${name} · ${dark ? t('Ciemny wariant', 'Dark variant') : t('Jasny wariant', 'Light variant')}`}
    accessibilityState={{ selected, disabled: busy }}
    disabled={busy}
    onPress={() => choose(palette.id)}
    style={({ pressed }) => [galleryStyles.swatch, {
      borderColor: pressed || selected ? c.accent : 'transparent',
      transform: [{ scale: pressed ? 0.94 : 1 }],
    }]}
  >
    <View style={[galleryStyles.orb, { borderColor: `${palette.ink}30` }]}>
      <LinearGradient colors={[palette.paper, palette.tint, palette.accent]} locations={[0.08, 0.46, 1]}
        start={dark ? { x: 0.8, y: 0.15 } : { x: 0.18, y: 0.9 }}
        end={dark ? { x: 0.05, y: 0.95 } : { x: 0.9, y: 0.05 }}
        style={StyleSheet.absoluteFill} />
    </View>
    <View style={[galleryStyles.badge, { borderColor: c.line, backgroundColor: c.paper }]}>
      <Icon name={dark ? 'moon-outline' : 'sunny-outline'} size={10} />
    </View>
  </Pressable>;
}

const galleryStyles = StyleSheet.create({
  row: { flexDirection: 'row', gap: 8 },
  card: { flex: 1, gap: 4, padding: 6, borderWidth: 1, borderRadius: 12 },
  samples: { flexDirection: 'row', justifyContent: 'center', gap: 3 },
  swatch: { width: 44, height: 44, borderRadius: 22, borderWidth: 2, padding: 2 },
  orb: { flex: 1, borderRadius: 18, borderWidth: 1, overflow: 'hidden' },
  badge: {
    position: 'absolute', right: -1, bottom: -1, width: 16, height: 16,
    borderRadius: 8, borderWidth: 1, alignItems: 'center', justifyContent: 'center',
  },
});
