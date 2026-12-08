/**
 * Wallpaper-luminance-adaptive ink (UIA-R14).
 *
 * The shell sidebar is the first grid column of `.mp-shell-layout`, so nothing opaque is ever behind
 * it: it is glass over the bare wallpaper. A fixed dark ink therefore fails as soon as the wallpaper
 * is dark, and the glass alpha floor cannot be raised without inverting the transparency slider.
 * Instead the ink follows the luminance of the wallpaper *as rendered through the glass tier*.
 *
 * This module holds the pure math plus the small DOM readers; the React wiring lives in
 * `hooks/useWallpaperTone.ts`. Every number here is pinned by `tests/unit/uia-batch3-contracts.test.tsx`.
 */

export type WallTone = "light" | "dark";
export type Rgb = readonly [number, number, number];

/** Root attribute the tone is published as (`light` | `dark`). */
export const WALL_TONE_ATTRIBUTE = "data-wall-tone";
/** Apple names ~35% black as the dimming figure for clear glass over bright media. */
export const WALL_SCRIM_ALPHA = 0.35;
/** WCAG 2.1 AA contrast for normal-size text. */
export const AA_TEXT_RATIO = 4.5;

/** `--glass-alpha: clamp(0, calc(0.42 * var(--glass-opacity-eff) * var(--glass-alpha-scale)), 0.98)` (shell.css). */
export const GLASS_ALPHA_BASE = 0.42;
export const GLASS_ALPHA_MAX = 0.98;

/** Selection plate painted over the sidebar by `.mp-nav-item[aria-current="page"]` / `.mp-nav-indicator`. */
export const LIGHT_TONE_PLATE = { rgb: [0, 122, 255] as Rgb, alpha: 0.12 };
export const DARK_TONE_PLATE = { rgb: [255, 255, 255] as Rgb, alpha: 0.16 };

/**
 * The inks the sidebar paints, per tone. The light set is the shipped token set
 * (`--color-ink-primary`, `--color-ink-secondary`, `--color-accent-text`); the dark set is declared
 * by the `:root[data-wall-tone="dark"]` block in `components/styles/components/sidebar.css`.
 */
export const LIGHT_TONE_INKS = {
  primary: [0x20, 0x21, 0x24] as Rgb,
  secondary: [0x40, 0x54, 0x62] as Rgb,
  accent: [0x00, 0x4c, 0x9e] as Rgb,
};
export const DARK_TONE_INKS = {
  primary: [0xf4, 0xf6, 0xf9] as Rgb,
  secondary: [0xcf, 0xd6, 0xdf] as Rgb,
  accent: [0xa9, 0xd6, 0xff] as Rgb,
};

const WHITE: Rgb = [255, 255, 255];
const BLACK: Rgb = [0, 0, 0];
/** `--color-wall-solid` (tokens.css) — what shows when the wallpaper image is hidden. */
const FALLBACK_WALL_SOLID: Rgb = [231, 236, 241];

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** sRGB channel (0..255) to linear light, WCAG 2.1 reference curve. */
export function channelToLinear(channel: number): number {
  const c = clamp(channel, 0, 255) / 255;
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

export function relativeLuminance(rgb: Rgb): number {
  return (
    0.2126 * channelToLinear(rgb[0]) +
    0.7152 * channelToLinear(rgb[1]) +
    0.0722 * channelToLinear(rgb[2])
  );
}

export function contrastRatio(a: Rgb, b: Rgb): number {
  const l1 = relativeLuminance(a);
  const l2 = relativeLuminance(b);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

/** Source-over compositing, in the sRGB space the browser blends in. */
export function mix(foreground: Rgb, background: Rgb, alpha: number): Rgb {
  const a = clamp(alpha, 0, 1);
  return [
    foreground[0] * a + background[0] * (1 - a),
    foreground[1] * a + background[1] * (1 - a),
    foreground[2] * a + background[2] * (1 - a),
  ];
}

/** CSS `filter: brightness(p%)` multiplies the sRGB channel values and clamps. */
export function applyBrightness(rgb: Rgb, percent: number): Rgb {
  const factor = clamp(percent, 0, 400) / 100;
  return [
    clamp(rgb[0] * factor, 0, 255),
    clamp(rgb[1] * factor, 0, 255),
    clamp(rgb[2] * factor, 0, 255),
  ];
}

export interface WallToneInput {
  /**
   * Mean sRGB of the wallpaper as rendered: the sampled image with the `brightness()` filter
   * applied, composited over `--color-wall-solid` with `--surface-wall-image-opacity`.
   */
  wallpaperRgb: Rgb;
  /** Alpha of the glass tier painted over the wallpaper (0..1). */
  glassAlpha: number;
  /** `[data-glass-thin]` is set: the glass tier already promotes secondary ink to primary ink. */
  glassThin: boolean;
}

export interface WallToneEvaluation {
  tone: WallTone;
  /** Worst AA ratio the sidebar reaches with the light tone (shipped inks, no scrim). */
  lightRatio: number;
  /** Worst AA ratio the sidebar reaches with the dark tone (light inks over the dimming layer). */
  darkRatio: number;
}

/**
 * Predict the sidebar background for both tones and pick the one whose worst ink still reaches AA.
 * Light wins whenever it already passes, so a light wallpaper keeps the shipped appearance.
 */
export function evaluateWallTone({ wallpaperRgb, glassAlpha, glassThin }: WallToneInput): WallToneEvaluation {
  const glass = mix(WHITE, wallpaperRgb, glassAlpha);
  const darkBackground = mix(BLACK, glass, 1 - WALL_SCRIM_ALPHA);
  const lightSecondaryInk = glassThin ? LIGHT_TONE_INKS.primary : LIGHT_TONE_INKS.secondary;

  const lightRatio = Math.min(
    contrastRatio(LIGHT_TONE_INKS.primary, glass),
    contrastRatio(lightSecondaryInk, glass),
    contrastRatio(LIGHT_TONE_INKS.accent, mix(LIGHT_TONE_PLATE.rgb, glass, LIGHT_TONE_PLATE.alpha)),
  );
  const darkRatio = Math.min(
    contrastRatio(DARK_TONE_INKS.primary, darkBackground),
    contrastRatio(DARK_TONE_INKS.secondary, darkBackground),
    contrastRatio(DARK_TONE_INKS.accent, mix(DARK_TONE_PLATE.rgb, darkBackground, DARK_TONE_PLATE.alpha)),
  );

  const tone: WallTone = lightRatio >= AA_TEXT_RATIO || darkRatio <= lightRatio ? "light" : "dark";
  return { tone, lightRatio, darkRatio };
}

export function resolveWallTone(input: WallToneInput): WallTone {
  return evaluateWallTone(input).tone;
}

export function applyWallTone(root: HTMLElement, tone: WallTone): void {
  if (root.getAttribute(WALL_TONE_ATTRIBUTE) === tone) return;
  root.setAttribute(WALL_TONE_ATTRIBUTE, tone);
}

/**
 * Mean colour of an already-decoded image, read through a 16x16 canvas.
 * Returns `null` when the pixels cannot be read (not decoded yet, or a tainted canvas).
 */
export function sampleImageRgb(image: HTMLImageElement, size = 16): Rgb | null {
  return sampleRegionRgb(image, 0, 0, image.naturalWidth, image.naturalHeight, size);
}

/**
 * Mean colour of a source sub-rectangle of an already-decoded image.
 * `sx, sy, sw, sh` are in natural-image pixels. Returns `null` on taint or zero area.
 */
export function sampleRegionRgb(
  image: HTMLImageElement,
  sx: number, sy: number, sw: number, sh: number,
  size = 16,
): Rgb | null {
  if (!image.complete || image.naturalWidth === 0 || image.naturalHeight === 0) return null;
  if (sw <= 0 || sh <= 0) return null;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) return null;
  try {
    context.imageSmoothingEnabled = true;
    context.imageSmoothingQuality = "high";
    context.drawImage(image, sx, sy, sw, sh, 0, 0, size, size);
    const { data } = context.getImageData(0, 0, size, size);
    let r = 0;
    let g = 0;
    let b = 0;
    const pixels = size * size;
    for (let i = 0; i < data.length; i += 4) {
      r += data[i] ?? 0;
      g += data[i + 1] ?? 0;
      b += data[i + 2] ?? 0;
    }
    return [r / pixels, g / pixels, b / pixels];
  } catch {
    return null;
  }
}

export interface SidebarRegion {
  sx: number; sy: number; sw: number; sh: number;
}

/**
 * Map the `.mp-sidebar` rect into the wallpaper image's natural pixel space,
 * accounting for `object-fit: cover; object-position: center`.
 * Returns `null` when the sidebar is absent or the region has zero area.
 */
export function computeSidebarRegion(
  image: HTMLImageElement,
  sidebar: Element | null,
): SidebarRegion | null {
  if (!sidebar) return null;
  const iw = image.naturalWidth;
  const ih = image.naturalHeight;
  if (iw === 0 || ih === 0) return null;
  const imgRect = image.getBoundingClientRect();
  const sideRect = sidebar.getBoundingClientRect();
  if (imgRect.width === 0 || imgRect.height === 0) return null;
  const s = Math.max(imgRect.width / iw, imgRect.height / ih);
  const dx = (imgRect.width - iw * s) / 2;
  const dy = (imgRect.height - ih * s) / 2;
  const sx = clamp((sideRect.left - imgRect.left - dx) / s, 0, iw);
  const sy = clamp((sideRect.top - imgRect.top - dy) / s, 0, ih);
  const sx2 = clamp((sideRect.right - imgRect.left - dx) / s, 0, iw);
  const sy2 = clamp((sideRect.bottom - imgRect.top - dy) / s, 0, ih);
  const sw = sx2 - sx;
  const sh = sy2 - sy;
  if (sw <= 0 || sh <= 0) return null;
  return { sx, sy, sw, sh };
}

function readCustomNumber(root: HTMLElement, name: string, fallback: number): number {
  const inline = root.style.getPropertyValue(name);
  const computed = inline || (typeof getComputedStyle === "function" ? getComputedStyle(root).getPropertyValue(name) : "");
  const value = Number.parseFloat(computed);
  return Number.isFinite(value) ? value : fallback;
}

/** `--glass-alpha` as the sidebar actually paints it (same formula as shell.css). */
export function readGlassAlpha(root: HTMLElement): number {
  const scale = readCustomNumber(root, "--glass-alpha-scale", 1);
  const opacity = clamp(readCustomNumber(root, "--glass-opacity", 1), 0.5, 2);
  return clamp(GLASS_ALPHA_BASE * opacity * scale, 0, GLASS_ALPHA_MAX);
}

/** `--surface-wall-image-opacity`: 0 under reduced transparency / high contrast / forced colors. */
export function readWallImageOpacity(root: HTMLElement): number {
  return clamp(readCustomNumber(root, "--surface-wall-image-opacity", 1), 0, 1);
}

function parseColor(raw: string): Rgb | null {
  const value = raw.trim();
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(value);
  if (hex) {
    const digits = hex[1]!;
    const full = digits.length === 3 ? digits.replace(/./g, "$&$&") : digits;
    return [0, 2, 4].map((offset) => Number.parseInt(full.slice(offset, offset + 2), 16)) as unknown as Rgb;
  }
  const rgb = /^rgba?\(([^)]*)\)$/i.exec(value);
  if (!rgb) return null;
  const parts = rgb[1]!.split(/[,\s/]+/).filter(Boolean).map(Number);
  if (parts.length < 3 || parts.slice(0, 3).some((part) => !Number.isFinite(part))) return null;
  return [parts[0]!, parts[1]!, parts[2]!];
}

/** `--color-wall-solid`, read from the resolved body background so `var()` and media overrides apply. */
export function readWallSolidRgb(): Rgb {
  if (typeof document === "undefined" || !document.body) return FALLBACK_WALL_SOLID;
  const parsed = parseColor(getComputedStyle(document.body).backgroundColor);
  return parsed ?? FALLBACK_WALL_SOLID;
}

/** Rendered wallpaper colour: brightness filter first, then the image opacity over the solid wall. */
export function renderWallpaperRgb(sampled: Rgb, brightness: number, opacity: number, wallSolid: Rgb): Rgb {
  return mix(applyBrightness(sampled, brightness), wallSolid, opacity);
}
