import catalog from '../../core/themes/catalog.json';

export const themeFamilies = catalog;
export type ThemeVariant = (typeof themeFamilies)[number]['light'];
type ThemeFamily = (typeof themeFamilies)[number];
type AppPalette = ThemeVariant & { button: string; onButton: string };
type Appearance = { family: ThemeFamily; palette: AppPalette; dark: boolean };

const variants = new Map<string, Appearance>();
for (const family of themeFamilies) {
  for (const mode of ['light', 'dark'] as const) {
    const palette = family[mode];
    const button = family === themeFamilies[0] ? palette.ink : palette.accent;
    variants.set(palette.id, { family, palette: { ...palette, button, onButton: palette.paper }, dark: mode === 'dark' });
  }
}
const defaultAppearance = variants.get('light')!;

export function appearance(theme: string) {
  return variants.get(theme) ?? defaultAppearance;
}
