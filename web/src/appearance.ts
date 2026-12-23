// User-customizable appearance, applied through CSS custom properties and
// data attributes on <html>. Stored locally per browser.

export type ThemePref = 'system' | 'light' | 'dark' | 'midnight';
export type RadiusPref = 'sharp' | 'soft' | 'round';
export type DensityPref = 'comfortable' | 'compact';
export type FontPref = 'small' | 'medium' | 'large';
export type BackgroundPref = 'glow' | 'grid' | 'plain';
export type CardsPref = 'elevated' | 'flat' | 'outline';
export type SidebarPref = 'expanded' | 'icons';
export type MotionPref = 'full' | 'reduced';

export interface Appearance {
  theme: ThemePref;
  accent: string;
  radius: RadiusPref;
  density: DensityPref;
  font_scale: FontPref;
  background: BackgroundPref;
  cards: CardsPref;
  sidebar: SidebarPref;
  motion: MotionPref;
  custom_css: string;
}

export const ACCENTS: { key: string; label: string; color: string }[] = [
  { key: 'teal', label: 'Teal', color: '#0d9488' },
  { key: 'indigo', label: 'Indigo', color: '#5b5bd6' },
  { key: 'coral', label: 'Coral', color: '#ea5b3f' },
  { key: 'amber', label: 'Amber', color: '#d98a1a' },
  { key: 'rose', label: 'Rose', color: '#d6457f' },
  { key: 'lime', label: 'Lime', color: '#5f9e2f' },
];

export const DEFAULT_APPEARANCE: Appearance = {
  theme: 'system',
  accent: ACCENTS[0].color,
  radius: 'soft',
  density: 'comfortable',
  font_scale: 'medium',
  background: 'glow',
  cards: 'elevated',
  sidebar: 'expanded',
  motion: 'full',
  custom_css: '',
};

const KEY = 'lantern.appearance.v1';

export function loadAppearance(): Appearance {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return { ...DEFAULT_APPEARANCE };
    const parsed = JSON.parse(raw) as Partial<Appearance>;
    return { ...DEFAULT_APPEARANCE, ...parsed };
  } catch {
    return { ...DEFAULT_APPEARANCE };
  }
}

export function saveAppearance(a: Appearance): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(a));
  } catch {
    // Private mode or storage full: customization still applies for this session.
  }
}

export function resolveTheme(theme: ThemePref): 'light' | 'dark' | 'midnight' {
  if (theme === 'system') {
    return window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  }
  return theme;
}

function contrastText(hex: string): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return '#ffffff';
  const n = parseInt(m[1], 16);
  const r = (n >> 16) & 255;
  const g = (n >> 8) & 255;
  const b = n & 255;
  // Relative luminance approximation (sRGB -> linear).
  const lin = (c: number) => {
    const v = c / 255;
    return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  };
  const lum = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
  return lum > 0.55 ? '#07110f' : '#ffffff';
}

export function applyAppearance(a: Appearance): void {
  const root = document.documentElement;
  const theme = resolveTheme(a.theme);
  root.dataset.theme = theme;
  root.dataset.radius = a.radius;
  root.dataset.density = a.density;
  root.dataset.font = a.font_scale;
  root.dataset.bg = a.background;
  root.dataset.cards = a.cards;
  root.dataset.sidebar = a.sidebar;
  root.dataset.motion = a.motion;
  root.style.colorScheme = theme === 'light' ? 'light' : 'dark';
  root.style.setProperty('--accent', a.accent);
  root.style.setProperty('--accent-fg', contrastText(a.accent));
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) {
    meta.setAttribute('content', theme === 'light' ? '#f3f1ec' : theme === 'midnight' ? '#070c18' : '#0c1211');
  }
  let style = document.getElementById('lantern-custom-css') as HTMLStyleElement | null;
  if (!style) {
    style = document.createElement('style');
    style.id = 'lantern-custom-css';
    document.head.appendChild(style);
  }
  style.textContent = a.custom_css || '';
}
