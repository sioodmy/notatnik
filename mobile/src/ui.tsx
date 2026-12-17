import Ionicons from '@expo/vector-icons/Ionicons';
import { isLoaded, useFonts } from 'expo-font';
import { createContext, useContext, useEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react';
import {
  AccessibilityInfo, Animated, BackHandler, Platform, Pressable, ScrollView,
  StyleSheet, Text, TextInput, View, useWindowDimensions, type TextInputProps, type TextProps, type TextStyle, type ViewStyle,
} from 'react-native';
import { KeyboardController, useGenericKeyboardHandler, type NativeEvent } from 'react-native-keyboard-controller';
import Reanimated, { useAnimatedStyle, useSharedValue } from 'react-native-reanimated';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { Settings } from './model';
import { phosphor } from './phosphor';
import { appearance } from './themes';

const inter = {
  InterRegular: require('../assets/fonts/Inter-Regular.ttf'),
  InterMedium: require('../assets/fonts/Inter-Medium.ttf'),
  InterSemiBold: require('../assets/fonts/Inter-SemiBold.ttf'),
  InterBold: require('../assets/fonts/Inter-Bold.ttf'),
};
const fonts = {
  LexendRegular: require('../assets/fonts/Lexend-Regular.ttf'),
  LexendMedium: require('../assets/fonts/Lexend-Medium.ttf'),
  LexendSemiBold: require('../assets/fonts/Lexend-SemiBold.ttf'),
  LexendBold: require('../assets/fonts/Lexend-Bold.ttf'),
  PhosphorNotatnik: require('../assets/fonts/Phosphor-Notatnik.ttf'),
  ...(Platform.OS === 'android' ? inter : {}),
};

export function useInterfaceFonts() {
  const [loaded, error] = useFonts(fonts);
  return loaded || !!error;
}

export function typeface(weight: TextStyle['fontWeight'] = '400', italic = false): TextStyle {
  if (Platform.OS !== 'android' || !isLoaded('InterRegular')) return { fontWeight: weight, fontStyle: italic ? 'italic' : 'normal' };
  if (italic) return { fontFamily: 'sans-serif', fontWeight: weight, fontStyle: 'italic' };
  const value = weight === 'bold' ? 700 : Number(weight) || 400;
  const fontFamily = value >= 700 ? 'InterBold' : value >= 600 ? 'InterSemiBold' : value >= 500 ? 'InterMedium' : 'InterRegular';
  return { fontFamily: isLoaded(fontFamily) ? fontFamily : 'InterRegular', fontWeight: 'normal', fontStyle: 'normal' };
}

export function noteTypeface(weight: TextStyle['fontWeight'] = '400', italic = false): TextStyle {
  const value = weight === 'bold' ? 700 : Number(weight) || 400;
  const fontFamily = value >= 700 ? 'LexendBold' : value >= 600 ? 'LexendSemiBold' : value >= 500 ? 'LexendMedium' : 'LexendRegular';
  return { fontFamily, fontWeight: 'normal', fontStyle: italic ? 'italic' : 'normal' };
}

export const defaults: Settings = {
  language: 'pl',
  theme: 'light',
  sleepDays: 30,
  audioCleanupDays: 0,
  audioCleanupMinMb: 5,
};
export const Preferences = createContext(defaults);
export const ReducedMotion = createContext(true);
export function useUI() {
  const settings = useContext(Preferences);
  const reduced = useContext(ReducedMotion);
  const t = (pl: string, en: string) => settings.language === 'pl' ? pl : en;
  const { family, palette: c, dark } = appearance(settings.theme);
  return { ...settings, c, family, dark, t, reduced };
}

export function useMotionPreference() {
  const [reduced, set] = useState<boolean>();
  useEffect(() => {
    AccessibilityInfo.isReduceMotionEnabled().then(set).catch(() => set(true));
    const sub = AccessibilityInfo.addEventListener('reduceMotionChanged', set);
    return () => sub.remove();
  }, []);
  return reduced ?? true;
}

export function useBack(onBack?: () => void) {
  const latest = useRef(onBack);
  latest.current = onBack;
  const active = !!onBack;
  useEffect(() => {
    if (!active) return;
    const sub = BackHandler.addEventListener('hardwareBackPress', () => {
      latest.current?.();
      return true;
    });
    return () => sub.remove();
  }, [active]);
}

export const pageInset = 23;
export const dockClearance = 104;

export function useIPadLayout() {
  const { width } = useWindowDimensions();
  const { left, right } = useSafeAreaInsets();
  const usableWidth = Math.max(0, width - left - right);
  return { usableWidth, expanded: Platform.OS === 'ios' && Platform.isPad && usableWidth >= 744 };
}

export const styles = StyleSheet.create({
  row: { flexDirection: 'row', alignItems: 'center', gap: 10 },
  grow: { flex: 1 },
  pad: { paddingHorizontal: 20, paddingVertical: 12 },
  center: { justifyContent: 'center', alignItems: 'center' },
  title: { fontSize: 32, fontWeight: '700', letterSpacing: -1.44 },
  heading: { fontSize: 20, fontWeight: '600', letterSpacing: -0.64 },
  small: { fontSize: 14, lineHeight: 20 },
  pane: { width: '100%', maxWidth: 760, alignSelf: 'center' },
  top: { height: 56, flexDirection: 'row', alignItems: 'center', paddingHorizontal: 10, paddingBottom: 4, gap: 2 },
  capsule: {
    borderRadius: 28, borderWidth: StyleSheet.hairlineWidth,
    shadowColor: '#17121b', shadowOpacity: 0.13, shadowRadius: 10,
    shadowOffset: { width: 0, height: 4 }, elevation: 3,
  },
});

type IoniconName = ComponentProps<typeof Ionicons>['name'];
export type IconName = IoniconName | keyof typeof phosphor;
export function Txt({ style, muted, ...props }: TextProps & { muted?: boolean }) {
  const { c } = useUI();
  const text = StyleSheet.flatten(style);
  return <Text {...props} style={[{ color: muted ? c.dim : c.ink, fontSize: 16, letterSpacing: -0.25 }, text,
    !text?.fontFamily && typeface(text?.fontWeight, text?.fontStyle === 'italic')]} />;
}

export function Icon({ name, color, size = 22 }: { name: IconName; color?: string; size?: number }) {
  const { c } = useUI();
  if (name in phosphor && isLoaded('PhosphorNotatnik')) return <Text accessible={false} allowFontScaling={false}
    style={{ fontFamily: 'PhosphorNotatnik', fontSize: size, includeFontPadding: false, color: color ?? c.ink }}>
    {phosphor[name as keyof typeof phosphor]}
  </Text>;
  const fallback = name === 'sidebar' ? 'albums-outline' : name === 'list-checks' ? 'checkmark-circle-outline' : name.startsWith('text-') ? 'text-outline' : name;
  return <Ionicons name={fallback as IoniconName} color={color ?? c.ink} size={size} />;
}

type ButtonProps = {
  label: string;
  icon?: IconName;
  onPress: () => void;
  disabled?: boolean;
  solid?: boolean;
  quiet?: boolean;
  active?: boolean;
  style?: ViewStyle;
};
export function Button({ label, icon, onPress, disabled, solid, quiet, active, style }: ButtonProps) {
  const { c } = useUI();
  const color = solid ? c.onButton : quiet ? c.ink : c.accent;
  return <Pressable accessibilityRole="button" accessibilityLabel={label} disabled={disabled} onPress={onPress}
    style={({ pressed }) => [styles.row, styles.center, {
      minHeight: 44, paddingHorizontal: solid ? 16 : 8, borderRadius: 14, gap: 6,
      backgroundColor: solid ? c.button : active ? c.tint : 'transparent', opacity: disabled ? 0.38 : pressed ? 0.6 : 1,
    }, style]}>
    {icon && <Icon name={icon} color={color} size={19} />}
    <Txt style={{ fontWeight: '600', color, flexShrink: 1, textAlign: 'center' }}>{label}</Txt>
  </Pressable>;
}

export function Action({ label, icon, onPress, disabled, active, style, color, size }: Omit<ButtonProps, 'icon'> & { icon: IconName; color?: string; size?: number }) {
  const { c } = useUI();
  return <Pressable accessibilityRole="button" accessibilityLabel={label} onPress={onPress} disabled={disabled}
    style={({ pressed }) => [styles.center, {
      width: 44, height: 44, borderRadius: 22, opacity: disabled ? 0.36 : pressed ? 0.57 : 1,
      backgroundColor: active ? c.tint : 'transparent',
    }, style]}>
    <Icon name={icon} color={color ?? (active ? c.accent : c.ink)} size={size} />
  </Pressable>;
}

export function Row({ icon, label, detail, onPress, color, end, disabled }: {
  icon: IconName; label: string; detail?: string; onPress: () => void; color?: string; end?: ReactNode; disabled?: boolean;
}) {
  const { c } = useUI();
  return <Pressable accessibilityRole="button" disabled={disabled} onPress={onPress}
    style={({ pressed }) => [styles.row, { minHeight: 50, paddingVertical: 8, opacity: pressed || disabled ? 0.5 : 1 }]}>
    <Icon name={icon} color={color ?? c.dim} />
    <View style={styles.grow}>
      <Txt style={{ fontSize: 17, fontWeight: '500' }}>{label}</Txt>
      {!!detail && <Txt muted style={styles.small}>{detail}</Txt>}
    </View>
    {end ?? <Icon name="chevron-forward" color={c.dim} size={16} />}
  </Pressable>;
}

export function Field({ style, inputRef, ...props }: TextInputProps & { inputRef?: React.Ref<TextInput> }) {
  const { c } = useUI();
  const text = StyleSheet.flatten(style);
  return <TextInput ref={inputRef} placeholderTextColor={c.dim} selectionColor={c.accent} {...props}
    style={[{ backgroundColor: c.wash, color: c.ink, fontSize: 17, borderRadius: 14, paddingHorizontal: 14, paddingVertical: 12, minHeight: 48 }, text,
      !text?.fontFamily && typeface(text?.fontWeight, text?.fontStyle === 'italic')]} />;
}

export function Group({ title, children }: { title: string; children: ReactNode }) {
  return <View style={{ gap: 5, marginTop: 12 }}>
    <Txt muted style={{ fontWeight: '600', fontSize: 13, letterSpacing: 0.4 }}>{title.toLocaleUpperCase()}</Txt>
    {children}
  </View>;
}

export function Segments<T extends string | number>({ items, value, onChange, disabled }: {
  items: [T, string][]; value: T | null; onChange: (value: T) => void; disabled?: boolean;
}) {
  const { c } = useUI();
  return <View style={[styles.row, { padding: 4, backgroundColor: c.wash, borderRadius: 14, gap: 2 }]}>
    {items.map(([v, title]) => <Pressable key={v} onPress={() => onChange(v)} disabled={disabled} accessibilityRole="button" accessibilityState={{ selected: v === value, disabled }}
      style={[styles.grow, styles.center, { minHeight: 36, backgroundColor: v === value ? c.paper : 'transparent', borderRadius: 11 }]}>
      <Txt style={{ fontSize: 14, fontWeight: v === value ? '600' : '400', textAlign: 'center' }}>{title}</Txt>
    </Pressable>)}
  </View>;
}

export function Reveal({ children, style, side }: { children: ReactNode; style?: ViewStyle; side?: boolean }) {
  const { reduced } = useUI();
  const value = useRef(new Animated.Value(reduced ? 1 : 0)).current;
  useEffect(() => {
    const anim = Animated.timing(value, { toValue: 1, duration: reduced ? 0 : 210, useNativeDriver: true });
    anim.start();
    return () => anim.stop();
  }, [reduced, value]);
  const distance = value.interpolate({ inputRange: [0, 1], outputRange: [side ? 48 : 22, 0] });
  return <Animated.View style={[style, { opacity: value, transform: [side ? { translateX: distance } : { translateY: distance }] }]}>
    {children}
  </Animated.View>;
}

function KeyboardSpacer({ enabled, padding = 0 }: { enabled: boolean; padding?: number }) {
  const { bottom } = useSafeAreaInsets();
  const height = useSharedValue(KeyboardController.state().height);
  const updateHeight = (event: NativeEvent) => {
    'worklet';
    height.value = event.height;
  };
  useGenericKeyboardHandler({ onMove: updateHeight, onInteractive: updateHeight, onEnd: updateHeight }, []);
  const style = useAnimatedStyle(() => ({
    // The native height includes the navigation bar when drawing edge-to-edge.
    height: padding + (enabled ? Math.max(bottom, height.value) : bottom),
  }));
  return <Reanimated.View pointerEvents="none" style={style} />;
}

export function Layer({
  children,
  keyboard,
  transition,
  tabletMaxWidth,
}: {
  children: ReactNode;
  keyboard?: boolean;
  transition?: Animated.Value;
  tabletMaxWidth?: number;
}) {
  const { c } = useUI();
  const { top, left, right } = useSafeAreaInsets();
  const { expanded } = useIPadLayout();
  const useTabletWidth = expanded && tabletMaxWidth !== undefined;
  const inset = { flex: 1, paddingTop: top, paddingLeft: useTabletWidth ? left : 0, paddingRight: useTabletWidth ? right : 0 };
  const content = <>
    <View style={[styles.grow, styles.pane, useTabletWidth && { maxWidth: tabletMaxWidth }]}>{children}</View>
    <KeyboardSpacer enabled={!!keyboard} />
  </>;
  return <View accessibilityViewIsModal
    style={[StyleSheet.absoluteFill, { backgroundColor: transition ? undefined : c.paper }]}>
    {transition && <Animated.View pointerEvents="none" style={[StyleSheet.absoluteFill, { backgroundColor: c.paper, opacity: transition }]} />}
    {transition ? <View style={inset}>{content}</View>
      : <Reveal side style={inset}>{content}</Reveal>}
  </View>;
}

export function Sheet({ title, back, close, children, footer, actions }: {
  title?: string; back?: () => void; close: () => void; children: ReactNode; footer?: ReactNode; actions?: ReactNode;
}) {
  const { c, t } = useUI();
  const { top } = useSafeAreaInsets();
  useBack(back ?? close);
  return <View accessibilityViewIsModal
    style={[StyleSheet.absoluteFill, { justifyContent: 'flex-end', paddingTop: top + 10 }]}>
    <Pressable accessibilityLabel={t('Zamknij', 'Close')} onPress={close} style={[StyleSheet.absoluteFill, { backgroundColor: '#14121226' }]} />
    <Reveal style={{ maxHeight: '100%', width: '100%', maxWidth: 580, alignSelf: 'center', backgroundColor: c.sheet, borderTopLeftRadius: 28, borderTopRightRadius: 28 }}>
      <View style={{ alignSelf: 'center', marginTop: 9, width: 40, height: 5, borderRadius: 3, backgroundColor: c.line }} />
      <View style={[styles.row, { paddingHorizontal: 20, marginTop: 8, minHeight: 42 }]}>
        {back ? <Pressable accessibilityRole="button" accessibilityHint={t('Wróć', 'Go back')} onPress={back}
          style={({ pressed }) => [styles.row, styles.grow, { minHeight: 44, gap: 6, opacity: pressed ? 0.6 : 1 }]}>
          <Icon name="chevron-back" size={15} color={c.dim} />
          <Txt muted numberOfLines={2} style={styles.grow}>{title}</Txt>
        </Pressable> : title ? <Txt numberOfLines={2} style={[styles.heading, styles.grow, { fontSize: 18 }]}>{title}</Txt>
          : <View style={styles.grow} />}
        {actions}
        <Action icon="close" label={t('Zamknij', 'Close')} onPress={close} color={c.dim} size={20} />
      </View>
      <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={{ paddingHorizontal: 20, paddingVertical: 12, gap: 12 }}>{children}</ScrollView>
      {footer && <View style={{ paddingHorizontal: 20, paddingTop: 6 }}>{footer}</View>}
      <KeyboardSpacer enabled padding={24} />
    </Reveal>
  </View>;
}
