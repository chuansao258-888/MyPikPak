/** UI-74 / UI-80: which ink is readable on the wallpaper, on the content panel and on glass. */
export type WallInk = "light" | "dark";

/** Relative luminance of `--color-ink-primary` (#202124), and the grey of `--wall-ink-light-shadow`. */
const DARK_INK = 0.0152;
/** Relative luminance of `--color-ink-muted` (#556270), the palest text ink on glass. */
const MUTED_INK = 0.1195;
const SHADOW_GREY = 20 / 255;
/** What the shadow of the light ink covers at least of the ground directly behind a letter. */
const SHADOW_COVER = 0.4;
/** From this much white on, the panel carries its normal inks over any wallpaper. */
const DENSE_PANEL = 0.855;
/** Below this alpha scale the glass is clear (`data-glass-thin`). */
const CLEAR_GLASS = 0.6;

const toLinear = (value: number) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4);
const toGrey = (luminance: number) => (luminance <= 0.0031308 ? luminance * 12.92 : 1.055 * luminance ** (1 / 2.4) - 0.055);
const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);

/** `--surface-content-panel-bg` in tokens.css: the share of white at a glass alpha scale. */
export function contentPanelWhite(glassAlphaScale: number): number {
  return Math.min(0.98, Math.max(0, 1.3231 * (glassAlphaScale - 0.35)));
}

/** `--glass-alpha` in tokens.css: sidebar, toolbar and ball. */
export function thinGlassWhite(glassAlphaScale: number): number {
  return Math.min(0.98, 0.42 * glassAlphaScale);
}

/** `--surface-card-bg` and `--surface-content-bg` in tokens.css: cards, lists and notices, with their floor. */
export function cardWhite(glassAlphaScale: number): number {
  return Math.min(0.98, Math.max(0.3, 0.86 * glassAlphaScale));
}

const over = (white: number, ground: number) => white + (1 - white) * ground;

function inkOn(grey: number): WallInk {
  const underLightInk = toLinear(grey * (1 - SHADOW_COVER) + SHADOW_GREY * SHADOW_COVER);
  return contrast(1, underLightInk) > contrast(toLinear(grey), DARK_INK) ? "light" : "dark";
}

/** null: the surface is light enough for its normal inks, the muted one included. */
function glassInkOn(white: number, under: number): WallInk | null {
  const ground = toLinear(over(white, under));
  // The sample is a mean: through thinner glass the darker places of the wallpaper need some room.
  if (contrast(ground, MUTED_INK) >= (white >= DENSE_PANEL ? 4.5 : 5)) return null;
  // Small letters: the shadow of the light ink counts for little, so the dark ink stays while it is readable.
  return contrast(ground, DARK_INK) >= 4.5 ? "dark" : "light";
}

export interface WallInks {
  page: WallInk;
  /** null: the panel is dense enough for its normal inks. */
  panel: WallInk | null;
  /** UI-80: thin glass on the wallpaper, a card on the wallpaper, a card on the content panel. */
  glass: WallInk | null;
  card: WallInk | null;
  panelCard: WallInk | null;
}

const ATTRIBUTES: Record<keyof WallInks, string> = {
  page: "data-page-ink",
  panel: "data-panel-ink",
  glass: "data-glass-ink",
  card: "data-card-ink",
  panelCard: "data-panel-card-ink",
};

/** What wallpaper-ink.css reads on the root; null takes all of them away. */
export function setInkAttributes(root: HTMLElement, inks: WallInks | null): void {
  for (const [name, attribute] of Object.entries(ATTRIBUTES)) {
    const ink = inks?.[name as keyof WallInks];
    if (ink) root.setAttribute(attribute, ink);
    else root.removeAttribute(attribute);
  }
}

/** `luminance` null: no sample yet, or a wallpaper that cannot be read. */
export function wallInks(luminance: number | null, brightness: number, glassAlphaScale: number): WallInks {
  const white = contentPanelWhite(glassAlphaScale);
  const card = cardWhite(glassAlphaScale);
  // Clear cards and notices also lie over posters and dark parts of a light wallpaper: one full ink there.
  const cardInk = (ground: number) => glassInkOn(card, ground) ?? (glassAlphaScale < CLEAR_GLASS ? "dark" : null);
  const wall = luminance === null ? 1 : Math.min(1, toGrey(luminance) * (brightness / 100));
  return {
    page: inkOn(wall),
    panel: white >= DENSE_PANEL ? null : inkOn(over(white, wall)),
    glass: glassInkOn(thinGlassWhite(glassAlphaScale), wall),
    card: cardInk(wall),
    panelCard: cardInk(over(white, wall)),
  };
}

/** Mean relative luminance of a picture, or null when its pixels cannot be read. */
export async function sampleWallpaper(src: string): Promise<number | null> {
  try {
    const image = new Image();
    image.crossOrigin = "anonymous";
    image.src = src;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = 32;
    canvas.height = 20;
    const context = canvas.getContext("2d", { willReadFrequently: true });
    if (!context) return null;
    // Transparent parts of a picture show the plain wall.
    context.fillStyle = getComputedStyle(document.documentElement).getPropertyValue("--color-wall-solid");
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    return meanLuminance(context.getImageData(0, 0, canvas.width, canvas.height).data);
  } catch {
    return null;
  }
}

/** RGBA bytes to their mean relative luminance. */
export function meanLuminance(pixels: ArrayLike<number>): number {
  let sum = 0;
  for (let i = 0; i < pixels.length; i += 4) {
    sum += 0.2126 * toLinear(pixels[i]! / 255) + 0.7152 * toLinear(pixels[i + 1]! / 255) + 0.0722 * toLinear(pixels[i + 2]! / 255);
  }
  return sum / (pixels.length / 4);
}
