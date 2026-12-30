import fs from "node:fs/promises";
import path from "node:path";
import { expect, type Locator, type Page } from "@playwright/test";

export const screenshotDir = path.resolve(import.meta.dirname, "../../../.local/fe01-screenshots");
export const tolerance = 2;
const axes = ["x", "y", "width", "height"] as const;
export type Box = [number, number, number, number];
export type Measurement = { name: string; measured: Box; adopted: Box; crop: string };

export async function open(page: Page, width = 1440, height = 900, scenario = "normal") {
  await page.setViewportSize({ width, height });
  await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
  await page.goto(`/?scenario=${scenario}&chrome=hidden`);
}

export async function signIn(page: Page, itemCount = 4) {
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  // FE-PERF-01/03: rows are virtualised, so a compact viewport mounts fewer options than the
  // fixture holds (980x700 grid: 15 of the 16 root rows). The loaded total is the option's
  // aria-setsize, which is what this gate is about.
  await expect(page.getByRole("option").first()).toHaveAttribute("aria-setsize", String(itemCount));
}

export async function settle(page: Page) {
  await page.mouse.move(0, 0);
  await page.evaluate(async () => {
    await document.fonts.ready;
    // The browser does not load a lazy picture below the screen, so its decode() never ends.
    const expected = Array.from(document.images).filter((image) => {
      const box = image.getBoundingClientRect();
      return image.loading !== "lazy" || image.complete || (box.top < innerHeight && box.bottom > 0);
    });
    await Promise.all(expected.map((image) => image.decode()));
    await new Promise(requestAnimationFrame);
    // The auto-dismissing toast does not move the measured layout and may unmount mid-animation.
    const layoutAnimations = document.getAnimations().filter((animation) =>
      !(animation.effect instanceof KeyframeEffect && animation.effect.target instanceof Element
        && animation.effect.target.matches(".mp-login-toast")));
    await Promise.all(layoutAnimations.map((animation) => animation.finished));
    await new Promise(requestAnimationFrame);
  });
}

export async function measure(locator: Locator, name: string, adopted: Box, crop = "—"): Promise<Measurement> {
  const box = await locator.boundingBox();
  if (!box) throw new Error(`${name}: missing bounding box`);
  const measured: Box = [box.x, box.y, box.width, box.height];
  for (const [index, axis] of axes.entries()) {
    expect(Math.abs(measured[index]! - adopted[index]!), `${name} ${axis}`).toBeLessThanOrEqual(tolerance);
  }
  return { name, measured, adopted, crop };
}

export async function record(page: Page, scene: string, boxes: Measurement[], fontSelector: string) {
  await fs.mkdir(screenshotDir, { recursive: true });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("DOM.enable");
  await cdp.send("CSS.enable");
  const { root } = await cdp.send("DOM.getDocument");
  const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector: fontSelector });
  const { fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId });
  await cdp.detach();
  const browser = page.context().browser()?.version();
  const environment = await page.evaluate(() => ({
    dpr: devicePixelRatio,
    scale: visualViewport?.scale,
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    language: navigator.language,
  }));
  await page.screenshot({ path: path.join(screenshotDir, `geometry-${scene}.png`) });
  await fs.writeFile(
    path.join(screenshotDir, `geometry-${scene}.json`),
    JSON.stringify({ browser, environment, fonts, boxes }, null, 2),
  );
}

export async function wallpaper(page: Page) {
  const result = await page.locator(".mp-wallpaper-img").evaluate(async (element: HTMLImageElement) => {
    await element.decode();
    const style = getComputedStyle(element);
    return {
      src: element.src,
      dimensions: [element.naturalWidth, element.naturalHeight],
      fit: style.objectFit,
      position: style.objectPosition,
    };
  });
  // RD-12 replaces the old wallpaper with the current original default.
  expect(result.dimensions).toEqual([2000, 1116]);
  expect(result.fit).toBe("cover");
  expect(result.position).toBe("50% 50%");
  return result.src;
}

type SurfaceStyle = {
  backgroundColor: string;
  backdropFilter: string;
  borderTopColor?: string;
  borderTopWidth?: string;
  boxShadowContains?: string;
};

export const glass = {
  backgroundColor: "rgba(255, 255, 255, 0.42)",
  backdropFilter: "blur(28px) saturate(1.4)",
  borderTopColor: "rgba(255, 255, 255, 0.72)",
} as const;

export const elevatedGlass = {
  backgroundColor: "rgba(246, 248, 251, 0.8)",
  backdropFilter: "blur(44px) saturate(1.5)",
  borderTopColor: "rgba(255, 255, 255, 0.85)",
} as const;

export const contentSolid = {
  backgroundColor: "rgba(255, 255, 255, 0.86)",
  backdropFilter: "none",
  borderTopColor: "rgba(0, 0, 0, 0)",
} as const;

// §2.4 content panel: solid fill, no blur, the 1px dark ring is a box-shadow (border is 0).
export const contentPanel = {
  backgroundColor: "rgba(255, 255, 255, 0.86)",
  backdropFilter: "none",
  borderTopWidth: "0px",
  boxShadowContains: "rgba(15, 23, 42, 0.05)",
} as const;

// The empty icon keeps the content fill / no blur while it still carries the light-glass outline.
export const emptyIcon = {
  backgroundColor: "rgba(255, 255, 255, 0.86)",
  backdropFilter: "none",
  borderTopColor: "rgba(255, 255, 255, 0.72)",
  borderTopWidth: "1px",
} as const;

export async function expectSurface(locator: Locator, expected: SurfaceStyle) {
  const styles = await locator.evaluateAll((elements) => elements.map((element) => {
    const style = getComputedStyle(element);
    return {
      backgroundColor: style.backgroundColor,
      backdropFilter: style.backdropFilter,
      borderTopColor: style.borderTopColor,
      borderTopWidth: style.borderTopWidth,
      boxShadow: style.boxShadow,
    };
  }));
  expect(styles.length).toBeGreaterThan(0);
  for (const style of styles) {
    expect(style.backgroundColor).toBe(expected.backgroundColor);
    expect(style.backdropFilter).toBe(expected.backdropFilter);
    if (expected.borderTopColor !== undefined) expect(style.borderTopColor).toBe(expected.borderTopColor);
    if (expected.borderTopWidth !== undefined) expect(style.borderTopWidth).toBe(expected.borderTopWidth);
    if (expected.boxShadowContains !== undefined) {
      expect(style.boxShadow).toContain(expected.boxShadowContains);
    }
  }
}

