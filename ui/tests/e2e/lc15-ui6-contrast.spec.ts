// UI-17: active chips, breadcrumb and page title keep >= 4.5:1 over every wallpaper at
// brightness 60/120 and transparency 0/100 (appearance matrix, UI-R67).
import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r6");
test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });
test.beforeAll(() => { fs.mkdirSync(SHOTS_DIR, { recursive: true }); });

const TARGETS = [
  ".mp-page-title",
  ".mp-files-root .mp-breadcrumb-row",
  ".mp-files-root .mp-filter-chip[aria-pressed=\"true\"]",
];

async function contrastSamples(page: Page, selectors: string[]) {
  const counts = await page.evaluate((targets) => targets.map((selector) => [selector, document.querySelectorAll(selector).length] as const), selectors);
  expect(counts.every(([, count]) => count > 0), `samples for ${JSON.stringify(counts)}`).toBe(true);
  const samples = await page.evaluate((targets) => targets.flatMap((selector) =>
    Array.from(document.querySelectorAll(selector), (element, index) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      const rect = range.getBoundingClientRect();
      const box = element.getBoundingClientRect();
      const left = Math.max(rect.left, box.left);
      const right = Math.min(rect.right, box.right);
      const top = Math.max(rect.top, box.top);
      const bottom = Math.min(rect.bottom, box.bottom);
      if (right - left <= 0 || bottom - top <= 0) return null;
      return {
        selector, index,
        color: getComputedStyle(element).color,
        x: Math.ceil(left), y: Math.ceil(top),
        width: Math.floor(right) - Math.ceil(left),
        height: Math.floor(bottom) - Math.ceil(top),
      };
    }).filter((item): item is NonNullable<typeof item> => item !== null),
  ), selectors);
  const hidden = await page.addStyleTag({ content: `${selectors.join(",")} { color: transparent !important; -webkit-text-fill-color: transparent !important; text-shadow: none !important; caret-color: transparent !important; }` });
  await page.waitForTimeout(40);
  const png = await page.screenshot();
  await hidden.evaluate((node) => node.parentNode?.removeChild(node));
  return page.evaluate(async ({ pngUrl, samples: items }) => {
    const image = new Image();
    image.src = pngUrl;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0);
    const luminance = ([r, g, b]: number[]) => {
      const linear = (channel: number) => {
        const srgb = channel / 255;
        return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * linear(r!) + 0.7152 * linear(g!) + 0.0722 * linear(b!);
    };
    return items.map(({ selector, index, color, x, y, width, height }) => {
      const foreground = luminance(color.match(/[\d.]+/g)!.slice(0, 3).map(Number));
      const pixels = context.getImageData(x, y, width, height).data;
      let minimum = Infinity;
      let pixel = "none";
      for (let i = 0; i < pixels.length; i += 4) {
        const background = luminance([pixels[i]!, pixels[i + 1]!, pixels[i + 2]!]);
        const ratio = (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05);
        if (ratio < minimum) { minimum = ratio; pixel = `${pixels[i]},${pixels[i + 1]},${pixels[i + 2]}`; }
      }
      return { selector, index, minimum, pixel, fg: color, rect: [x, y, width, height] };
    });
  }, { pngUrl: `data:image/png;base64,${png.toString("base64")}`, samples });
}

function glassAlphaScale(transparency: number) {
  const clamped = Math.max(0, Math.min(100, transparency));
  return clamped <= 50 ? 1.6 - (clamped / 50) * 0.6 : 1.0 - ((clamped - 50) / 50) * 0.65;
}

async function applyAppearance(page: Page, src: string, brightness: number, transparency: number) {
  const scale = glassAlphaScale(transparency);
  await page.evaluate(async ({ src: wallpaperSrc, brightness: bright, scale: alphaScale }) => {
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
  }, { src, brightness, scale });
  await page.waitForTimeout(50);
}

const WALLPAPERS = ["纸艺层叠（默认）", "虹彩柔光", "金箔和纸", "手绘水彩", "纸艺山丘"];

async function collectWallpaperSources(page: Page): Promise<Record<string, string>> {
  await page.getByRole("button", { name: "设置", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await dialog.getByRole("button", { name: "外观" }).click();
  const tiles = await dialog.locator(".mp-wallpaper-grid > button").evaluateAll((nodes) => nodes.map((node) => ({
    label: node.querySelector(".mp-wallpaper-tile-label")?.textContent ?? "",
    src: node.querySelector("img")?.getAttribute("src") ?? "",
  })));
  const sources: Record<string, string> = {};
  for (const tile of tiles) if (tile.src) sources[tile.label] = tile.src;
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  return sources;
}

test("UI-17 appearance matrix keeps chip, breadcrumb and title >= 4.5:1", async ({ page }) => {
  test.setTimeout(240_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const folder = page.locator(".mp-files-root .mp-file-card").filter({ hasText: "旅行照片" }).first();
  await folder.dblclick();
  await expect(page.locator(".mp-files-root .mp-breadcrumb-row")).toBeVisible();
  const sources = await collectWallpaperSources(page);
  expect(Object.keys(sources)).toEqual(WALLPAPERS);

  for (const wallpaper of WALLPAPERS) {
    for (const brightness of [60, 120]) {
      for (const transparency of [0, 100]) {
        await applyAppearance(page, sources[wallpaper]!, brightness, transparency);
        const samples = await contrastSamples(page, TARGETS);
        for (const sample of samples) {
          expect(
            sample.minimum,
            `${wallpaper} brightness=${brightness} transparency=${transparency} ${sample.selector}[${sample.index}] min=${sample.minimum}`,
          ).toBeGreaterThanOrEqual(4.5);
        }
        if (wallpaper === WALLPAPERS[0] && brightness === 60 && transparency === 100) {
          await page.screenshot({ path: path.join(SHOTS_DIR, "ui17-contrast-extreme-1440.png") });
        }
      }
    }
  }
});

test("UI-17 extreme appearance screenshot at 980", async ({ page }) => {
  test.setTimeout(90_000);
  await page.setViewportSize({ width: 980, height: 720 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const folder = page.locator(".mp-files-root .mp-file-card").filter({ hasText: "旅行照片" }).first();
  await folder.dblclick();
  await expect(page.locator(".mp-files-root .mp-breadcrumb-row")).toBeVisible();
  const sources = await collectWallpaperSources(page);
  await applyAppearance(page, sources[WALLPAPERS[0]!]!, 60, 100);
  const samples = await contrastSamples(page, TARGETS);
  for (const sample of samples) expect(sample.minimum, `${sample.selector}[${sample.index}] @980 min=${sample.minimum}`).toBeGreaterThanOrEqual(4.5);
  await page.screenshot({ path: path.join(SHOTS_DIR, "ui17-contrast-extreme-980.png") });
});
