import path from "node:path";
import { expect, type Page } from "@playwright/test";

/**
 * Lowest contrast per selector between the ink and the page under each letter. The letters are found by comparing
 * two pictures, with and without them; of their pixels the lowest twentieth, the blended edges, is left out.
 */
async function letterContrast(page: Page, selectors: string[], icons = false) {
  const boxes = await page.evaluate(([targets, svg]) => targets.flatMap((selector) => {
    const found = [];
    for (const element of document.querySelectorAll(selector)) {
      if (svg) {
        for (const icon of element.querySelectorAll("svg")) {
          const { left, top, width, height } = icon.getBoundingClientRect();
          const hit = document.elementFromPoint(left + width / 2, top + height / 2);
          if (hit && element.contains(hit)) found.push({ selector, ink: getComputedStyle(icon).color, left: Math.ceil(left), top: Math.ceil(top), width: Math.floor(width), height: Math.floor(height) });
        }
        continue;
      }
      const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const parent = walker.currentNode.parentElement!;
        if (!walker.currentNode.textContent!.trim() || parent.closest(".mp-sr-only")) continue;
        const range = document.createRange();
        range.selectNodeContents(walker.currentNode);
        const text = range.getBoundingClientRect();
        const box = parent.getBoundingClientRect();
        const left = Math.ceil(Math.max(text.left, box.left, 0));
        const top = Math.ceil(Math.max(text.top, box.top, 0));
        const width = Math.floor(Math.min(text.right, box.right, innerWidth)) - left;
        const height = Math.floor(Math.min(text.bottom, box.bottom, innerHeight)) - top;
        const hit = width > 2 && height > 2 ? document.elementFromPoint(left + width / 2, top + height / 2) : null;
        // Text under a floating control or beyond the edge of its scroller is not on screen.
        if (hit && element.contains(hit)) found.push({ selector, ink: getComputedStyle(parent).color, left, top, width, height });
      }
    }
    return found;
  }), [selectors, icons] as const);
  for (const selector of selectors) expect(boxes.some((box) => box.selector === selector), `nothing on screen for ${selector}`).toBe(true);
  const withLetters = (await page.screenshot()).toString("base64");
  const hidden = await page.addStyleTag({ content: "* { -webkit-text-fill-color: transparent !important; } svg { visibility: hidden !important; }" });
  await page.waitForTimeout(40);
  const without = (await page.screenshot()).toString("base64");
  await hidden.evaluate((node) => node.parentNode?.removeChild(node));
  return page.evaluate(async ({ pictures, items }) => {
    const [letters, ground] = await Promise.all(pictures.map(async (data) => {
      const image = new Image();
      image.src = `data:image/png;base64,${data}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d", { willReadFrequently: true })!;
      context.drawImage(image, 0, 0);
      return context;
    }));
    const luminance = (rgb: ArrayLike<number>, at = 0) => [0.2126, 0.7152, 0.0722].reduce((sum, share, channel) => {
      const srgb = rgb[at + channel]! / 255;
      return sum + share * (srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4);
    }, 0);
    const lowest: Record<string, number> = {};
    for (const { selector, ink, left, top, width, height } of items) {
      const a = letters!.getImageData(left, top, width, height).data;
      const b = ground!.getImageData(left, top, width, height).data;
      // A mixed colour is given in parts of one: color(srgb 0 0.2 0.4).
      const own = luminance(ink.match(/[\d.]+/g)!.map((part) => Number(part) * (ink.startsWith("color(") ? 255 : 1)));
      const ratios = [];
      for (let i = 0; i < a.length; i += 4) {
        if (Math.abs(a[i]! - b[i]!) + Math.abs(a[i + 1]! - b[i + 1]!) + Math.abs(a[i + 2]! - b[i + 2]!) < 90) continue;
        const under = luminance(b, i);
        ratios.push((Math.max(own, under) + 0.05) / (Math.min(own, under) + 0.05));
      }
      ratios.sort((x, y) => x - y);
      // No pixel differs: the text cannot be seen at all.
      const ratio = ratios[Math.floor(ratios.length * 0.05)] ?? 1;
      lowest[selector] = Math.min(lowest[selector] ?? Infinity, ratio);
    }
    return lowest;
  }, { pictures: [withLetters, without], items: boxes });
}

export async function expectReadable(page: Page, selectors: string[], where: string) {
  for (const [selector, ratio] of Object.entries(await letterContrast(page, selectors))) {
    expect(ratio, `${where} ${selector}`).toBeGreaterThanOrEqual(4.5);
  }
}

/** The icons in these elements: 3:1. */
export async function expectIconsVisible(page: Page, selectors: string[], where: string) {
  for (const [selector, ratio] of Object.entries(await letterContrast(page, selectors, true))) {
    expect(ratio, `${where} icons of ${selector}`).toBeGreaterThanOrEqual(3);
  }
}

function glassAlphaScale(transparency: number) {
  const clamped = Math.max(0, Math.min(100, transparency));
  return clamped <= 50 ? 1.6 - (clamped / 50) * 0.6 : 1.0 - ((clamped - 50) / 50) * 0.65;
}

/** The app's own choice of the ink; the server's root is ui/preview, so the module has its full path. */
const INK_MODULE = `/@fs/${path.resolve(import.meta.dirname, "../../../src/app/appearance/wallpaperInk.ts").replaceAll("\\", "/")}`;

export async function applyAppearance(page: Page, src: string, brightness: number, transparency: number) {
  const scale = glassAlphaScale(transparency);
  await page.evaluate(async ({ src: wallpaperSrc, brightness: bright, scale: alphaScale, inkModule }) => {
    const image = document.querySelector<HTMLImageElement>(".mp-wallpaper-img")!;
    if (image.getAttribute("src") !== wallpaperSrc) {
      image.src = wallpaperSrc;
      await image.decode().catch(() => undefined);
    }
    const root = document.documentElement;
    root.style.setProperty("--wallpaper-filter", `blur(0px) brightness(${bright}%)`);
    root.style.setProperty("--wallpaper-brightness", `${bright}%`);
    root.style.setProperty("--glass-alpha-scale", String(alphaScale));
    if (alphaScale < 0.6) root.setAttribute("data-glass-thin", "true");
    else root.removeAttribute("data-glass-thin");
    const { sampleWallpaper, setInkAttributes, wallInks } = await import(/* @vite-ignore */ inkModule) as typeof import("../../../src/app/appearance/wallpaperInk");
    setInkAttributes(root, wallInks(await sampleWallpaper(wallpaperSrc), bright, alphaScale));
  }, { src, brightness, scale, inkModule: INK_MODULE });
  await page.waitForTimeout(50);
}

/** A plain wallpaper with thin lines across it, so that no text stands on one flat colour. */
export const paintWallpaper = (page: Page, colours: readonly [string, string], line: string) => page.evaluate(([from, to, stroke]) => {
  const canvas = document.createElement("canvas");
  canvas.width = 1440;
  canvas.height = 900;
  const context = canvas.getContext("2d")!;
  const fill = context.createLinearGradient(0, 0, 1440, 900);
  fill.addColorStop(0, from);
  fill.addColorStop(1, to);
  context.fillStyle = fill;
  context.fillRect(0, 0, 1440, 900);
  context.strokeStyle = stroke;
  context.lineWidth = 2;
  for (let x = -900; x < 1440; x += 90) {
    context.beginPath();
    context.moveTo(x, 0);
    context.lineTo(x + 900, 900);
    context.stroke();
  }
  return canvas.toDataURL();
}, [...colours, line] as const);

/** Black and white fields of configurable light share, so every list surface spans both extremes. */
export const paintCheckerWallpaper = (page: Page, mean: "dark" | "light") => page.evaluate((tone) => {
  const canvas = document.createElement("canvas");
  canvas.width = 1440;
  canvas.height = 900;
  const context = canvas.getContext("2d")!;
  if (tone === "light") {
    const cell = 120;
    for (let y = 0; y < 900; y += cell) {
      for (let x = 0; x < 1440; x += cell) {
        const idx = (Math.floor(x / cell) + Math.floor(y / cell)) % 3;
        context.fillStyle = idx !== 0 ? "#ffffff" : "#000000";
        context.fillRect(x, y, cell, cell);
      }
    }
  } else {
    // Keep white area at ~6% so card ink flips to light, while every row still spans pure white and black.
    context.fillStyle = "#000000";
    context.fillRect(0, 0, 1440, 900);
    context.fillStyle = "#ffffff";
    for (let x = 0; x < 1440; x += 180) {
      context.fillRect(x + 40, 0, 11, 900);
    }
  }
  return canvas.toDataURL();
}, mean);
