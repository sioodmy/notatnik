import Ionicons from '@expo/vector-icons/Ionicons';
import { createContext, useCallback, useContext, useEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react';
import {
  AccessibilityInfo, Animated, BackHandler, Dimensions, Easing, Keyboard, Platform, Pressable, ScrollView,
  StyleSheet, Text, TextInput, View, type KeyboardEvent, type TextInputProps, type TextProps, type ViewStyle,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import type { Settings } from './model';

const palettes = {
  light: { paper: '#ffffff', ink: '#212124', dim: '#707077', line: '#e9e9ec', wash: '#f5f5f7', tint: '#fff0eb', accent: '#cf402b', button: '#d74731' },
  dark: { paper: '#19191b', ink: '#f5f5f6', dim: '#aaaab0', line: '#353538', wash: '#27272b', tint: '#472820', accent: '#ff8872', button: '#c63b25' },
  rose: { paper: '#fff9fc', ink: '#472538', dim: '#846276', line: '#efdae4', wash: '#f9eaf2', tint: '#f9dee9', accent: '#af3466', button: '#b13668' },
};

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
  return { ...settings, c: palettes[settings.theme], t, reduced };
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

export const styles = StyleSheet.create({
  row: { flexDirection: 'row', alignItems: 'center', gap: 10 },
  grow: { flex: 1 },
  pad: { paddingHorizontal: 20, paddingVertical: 12 },
  center: { justifyContent: 'center', alignItems: 'center' },
  title: { fontSize: 32, fontWeight: '700', letterSpacing: -1 },
  heading: { fontSize: 20, fontWeight: '600', letterSpacing: -0.4 },
  small: { fontSize: 14, lineHeight: 20 },
  pane: { width: '100%', maxWidth: 760, alignSelf: 'center' },
});

export type IconName = ComponentProps<typeof Ionicons>['name'];
export function Txt({ style, muted, ...props }: TextProps & { muted?: boolean }) {
  const { c } = useUI();
  return <Text {...props} style={[{ color: muted ? c.dim : c.ink, fontSize: 16, letterSpacing: -0.2 }, style]} />;
}

export function Icon({ name, color, size = 22 }: { name: IconName; color?: string; size?: number }) {
  const { c } = useUI();
  return <Ionicons name={name} color={color ?? c.ink} size={size} />;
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
  const color = solid ? '#fff' : quiet ? c.ink : c.accent;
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

export function Field({ style, ...props }: TextInputProps) {
  const { c } = useUI();
  return <TextInput placeholderTextColor={c.dim} selectionColor={c.accent} {...props}
    style={[{ backgroundColor: c.wash, color: c.ink, fontSize: 17, borderRadius: 14, paddingHorizontal: 14, paddingVertical: 12, minHeight: 48 }, style]} />;
}

export function Group({ title, children }: { title: string; children: ReactNode }) {
  return <View style={{ gap: 5, marginTop: 12 }}>
    <Txt muted style={{ fontWeight: '600', fontSize: 13, letterSpacing: 0.4 }}>{title.toLocaleUpperCase()}</Txt>
    {children}
  </View>;
}

export function Segments<T extends string | number>({ items, value, onChange }: {
  items: [T, string][]; value: T; onChange: (value: T) => void;
}) {
  const { c } = useUI();
  return <View style={[styles.row, { padding: 4, backgroundColor: c.wash, borderRadius: 14, gap: 2 }]}>
    {items.map(([v, title]) => <Pressable key={v} onPress={() => onChange(v)} accessibilityRole="button" accessibilityState={{ selected: v === value }}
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

export function useKeyboardAvoidance(
  enabled: boolean,
  bottomSafeInset: number,
  onChange?: (visible: boolean, height: number) => void,
) {
  const { reduced } = useUI();
  const containerRef = useRef<View>(null);
  const containerBottom = useRef(0);
  const lastEvent = useRef<KeyboardEvent | null>(null);
  const visibleRef = useRef(false);
  const [visible, setVisible] = useState(false);
  const spacerHeight = useRef(new Animated.Value(bottomSafeInset)).current;
  const currentTarget = useRef(bottomSafeInset);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  const animateTo = useCallback(
    (target: number, duration: number, isVisible: boolean) => {
      if (Math.abs(currentTarget.current - target) < 0.5 && isVisible === visibleRef.current) return;
      currentTarget.current = target;
      visibleRef.current = isVisible;
      if (reduced || duration <= 0) {
        spacerHeight.setValue(target);
      } else {
        Animated.timing(spacerHeight, {
          toValue: target,
          duration,
          easing: Platform.OS === 'ios' ? Easing.bezier(0.38, 0.7, 0.125, 1) : Easing.out(Easing.cubic),
          useNativeDriver: false,
        }).start();
      }
      setVisible(isVisible);
      onChangeRef.current?.(isVisible, isVisible ? target : 0);
    },
    [reduced, spacerHeight],
  );

  const computeOverlap = useCallback(
    (event: KeyboardEvent | null): number => {
      if (!event || !enabled) return bottomSafeInset;
      const { screenY, height } = event.endCoordinates;
      if (Platform.OS === 'ios' && screenY === 0) return bottomSafeInset;
      const bottomEdge = containerBottom.current || Dimensions.get('window').height;
      // When the OS already resized the window (e.g. Android adjustResize), bottomEdge <= screenY -> 0.
      // When edge-to-edge or iOS keeps full window height, bottomEdge - screenY equals exact keyboard height.
      const overlap = Math.max(0, bottomEdge - screenY);
      if (overlap === 0 && height > 0 && Platform.OS === 'ios') {
        return height;
      }
      return overlap;
    },
    [bottomSafeInset, enabled],
  );

  const measureContainer = useCallback(() => {
    containerRef.current?.measureInWindow((_x, y, _w, h) => {
      if (h > 0) {
        containerBottom.current = y + h;
        if (lastEvent.current && enabled) {
          const target = computeOverlap(lastEvent.current);
          animateTo(target, 0, true);
        }
      }
    });
  }, [animateTo, computeOverlap, enabled]);

  useEffect(() => {
    if (!enabled) {
      lastEvent.current = null;
      animateTo(bottomSafeInset, 0, false);
      return;
    }
    if (!lastEvent.current) {
      animateTo(bottomSafeInset, 0, false);
    }
    const showEvent = Platform.OS === 'ios' ? 'keyboardWillShow' : 'keyboardDidShow';
    const hideEvent = Platform.OS === 'ios' ? 'keyboardWillHide' : 'keyboardDidHide';
    const handleShow = (event: KeyboardEvent) => {
      lastEvent.current = event;
      const target = computeOverlap(event);
      const duration = Platform.OS === 'ios' ? Math.max(120, event.duration || 250) : 140;
      animateTo(target, duration, true);
    };
    const handleHide = (event: KeyboardEvent) => {
      lastEvent.current = null;
      const duration = Platform.OS === 'ios' ? Math.max(120, event.duration || 220) : 120;
      animateTo(bottomSafeInset, duration, false);
    };
    const subs = [
      Keyboard.addListener(showEvent, handleShow),
      Keyboard.addListener(hideEvent, handleHide),
    ];
    if (Platform.OS === 'ios') {
      subs.push(
        Keyboard.addListener('keyboardWillChangeFrame', event => {
          if (event.endCoordinates.height > 0 && lastEvent.current) {
            handleShow(event);
          }
        }),
      );
    }
    return () => subs.forEach(s => s.remove());
  }, [animateTo, bottomSafeInset, computeOverlap, enabled]);

  return { containerRef, onLayout: measureContainer, spacerHeight, keyboardVisible: visible };
}

export function Layer({
  children,
  keyboard,
  onKeyboardChange,
}: {
  children: ReactNode;
  keyboard?: boolean;
  onKeyboardChange?: (visible: boolean, height: number) => void;
}) {
  const { c } = useUI();
  const { top, bottom } = useSafeAreaInsets();
  const { containerRef, onLayout, spacerHeight } = useKeyboardAvoidance(!!keyboard, bottom, onKeyboardChange);
  return <View ref={containerRef} onLayout={onLayout} accessibilityViewIsModal
    style={[StyleSheet.absoluteFill, { backgroundColor: c.paper }]}>
    <Reveal side style={{ flex: 1, paddingTop: top }}>
      <View style={[styles.grow, styles.pane]}>{children}</View>
      <Animated.View style={{ height: spacerHeight }} />
    </Reveal>
  </View>;
}

export function Sheet({ title, close, children, footer }: { title: string; close: () => void; children: ReactNode; footer?: ReactNode }) {
  const { c, t } = useUI();
  const { top, bottom } = useSafeAreaInsets();
  const { containerRef, onLayout, spacerHeight } = useKeyboardAvoidance(true, bottom + 12);
  useBack(close);
  return <View ref={containerRef} onLayout={onLayout} accessibilityViewIsModal
    style={[StyleSheet.absoluteFill, { justifyContent: 'flex-end', paddingTop: top + 10 }]}>
    <Pressable accessibilityLabel={t('Zamknij', 'Close')} onPress={close} style={[StyleSheet.absoluteFill, { backgroundColor: '#14121755' }]} />
    <Reveal style={{ maxHeight: '100%', width: '100%', maxWidth: 580, alignSelf: 'center', backgroundColor: c.paper, borderTopLeftRadius: 28, borderTopRightRadius: 28 }}>
      <View style={[styles.row, { paddingHorizontal: 20, paddingTop: 12, paddingBottom: 4 }]}>
        <Txt numberOfLines={1} style={[styles.heading, styles.grow]}>{title}</Txt>
        <Action icon="close" label={t('Zamknij', 'Close')} onPress={close} style={{ backgroundColor: c.wash, width: 34, height: 34 }} />
      </View>
      <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={{ paddingHorizontal: 20, paddingVertical: 12, gap: 12 }}>{children}</ScrollView>
      {footer && <View style={{ paddingHorizontal: 20, paddingTop: 6 }}>{footer}</View>}
      <Animated.View style={{ height: spacerHeight }} />
    </Reveal>
  </View>;
}
