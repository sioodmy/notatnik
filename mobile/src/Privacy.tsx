import { useEffect, useRef } from 'react';
import { Animated, Pressable, StyleSheet, View } from 'react-native';
import Reanimated, { useAnimatedProps, useAnimatedStyle, useSharedValue, withSpring, withTiming } from 'react-native-reanimated';
import Svg, { Path, Rect } from 'react-native-svg';
import { Icon, Txt, styles, useUI } from './ui';

const Shackle = Reanimated.createAnimatedComponent(Path);

export function VaultLock({ open, size = 24, color }: { open: boolean; size?: number; color: string }) {
  const { reduced } = useUI();
  const progress = useSharedValue(open ? 1 : 0);
  useEffect(() => {
    progress.value = reduced ? Number(open) : withTiming(Number(open), { duration: 300 });
  }, [open, progress, reduced]);
  const animatedProps = useAnimatedProps(() => {
    const p = progress.value;
    const top = 7.5 - p * 1.8;
    const right = 18 + p * 2.8;
    return { d: `M 6 14 V ${top} C 6 ${top - 6}, ${right} ${top - 6}, ${right} ${top} V ${14 - p * 4.5}` };
  });
  return <Svg width={size} height={size} viewBox="0 0 26 27" accessible={false}>
    <Shackle animatedProps={animatedProps} fill="none" stroke={color} strokeWidth={1.8} strokeLinecap="round" />
    <Rect x={3} y={14} width={18} height={11} rx={3.5} fill="none" stroke={color} strokeWidth={1.8} />
    <Path d="M12 18.5v2" stroke={color} strokeWidth={1.8} strokeLinecap="round" />
  </Svg>;
}

export function usePrivacyColors() {
  const { dark } = useUI();
  return dark ? {
    ink: '#d1baff', surface: '#251f36', line: '#4d4066', badge: '#3a2f50',
  } : {
    ink: '#64449a', surface: '#f5f0ff', line: '#ded1f3', badge: '#eae0fa',
  };
}

export function PrivacyBadge({ full }: { full?: boolean }) {
  const p = usePrivacyColors();
  const { t } = useUI();
  return <View style={[styles.row, privacyStyles.badge, { backgroundColor: p.badge, alignSelf: full ? 'flex-start' : undefined }]}>
    <Icon name="lock-closed-outline" color={p.ink} size={13} />
    <Txt style={{ color: p.ink, fontSize: 12, fontWeight: '600', includeFontPadding: false }}>
      {full ? t('Prywatna notatka', 'Private note') : t('Prywatna', 'Private')}
    </Txt>
  </View>;
}

export function VaultAction({ open, onPress }: { open: boolean; onPress: () => void }) {
  const p = usePrivacyColors();
  const { c, t } = useUI();
  return <Pressable accessibilityRole="button"
    accessibilityLabel={open ? t('Zablokuj prywatne', 'Lock private notes') : t('Odblokuj prywatne', 'Unlock private notes')}
    onPress={onPress} style={({ pressed }) => [styles.center, privacyStyles.action,
      { backgroundColor: open || pressed ? p.badge : 'transparent' }]}>
    <VaultLock open={open} color={open ? p.ink : c.ink} size={22} />
  </Pressable>;
}

export function VaultKey({ label, children, disabled, onPress }: {
  label: string; children: React.ReactNode; disabled: boolean; onPress: () => void;
}) {
  const { c, reduced } = useUI();
  const scale = useRef(new Animated.Value(1)).current;
  function press(toValue: number) {
    if (reduced) return;
    Animated.spring(scale, { toValue, useNativeDriver: true, speed: 38, bounciness: 3 }).start();
  }
  return <Animated.View style={[privacyStyles.key, { transform: [{ scale }] }]}>
    <Pressable accessibilityRole="button" accessibilityLabel={label} disabled={disabled}
      onPressIn={() => press(0.9)} onPressOut={() => press(1)} onPress={onPress}
      style={({ pressed }) => [styles.center, privacyStyles.keyFace,
        { backgroundColor: pressed ? c.tint : c.wash, opacity: disabled ? 0.44 : 1 }]}>
      {children}
    </Pressable>
  </Animated.View>;
}

export function PinDot({ filled, color }: { filled: boolean; color: string }) {
  const { reduced } = useUI();
  const fill = useSharedValue(filled ? 1 : 0);
  useEffect(() => {
    fill.value = reduced ? Number(filled) : withSpring(Number(filled), { damping: 15, stiffness: 310 });
  }, [fill, filled, reduced]);
  const motion = useAnimatedStyle(() => ({
    opacity: fill.value,
    transform: [{ scale: 0.6 + 0.4 * fill.value }],
  }));
  return <View style={[privacyStyles.dot, { borderColor: color }]}>
    <Reanimated.View style={[StyleSheet.absoluteFill, { borderRadius: 4, backgroundColor: color }, motion]} />
  </View>;
}

const privacyStyles = StyleSheet.create({
  badge: { borderRadius: 9, paddingHorizontal: 8, paddingVertical: 4, gap: 5 },
  action: { width: 44, height: 44, borderRadius: 22 },
  key: { flex: 1, alignItems: 'center' },
  keyFace: { width: '100%', maxWidth: 56, aspectRatio: 1, minHeight: 44, borderRadius: 99 },
  dot: { width: 10, height: 10, borderWidth: 1, borderRadius: 5 },
});
