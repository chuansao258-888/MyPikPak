// UI-17 / UI-74: active chips and all text on the bare page or panel keep >= 4.5:1 over every wallpaper at
// brightness 60/120 and transparency 0/100 (appearance matrix, UI-R67). A chip is measured against its plate;
// text without a plate against the pixels that are really under its letters, the shadow of the light ink included.
import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { applyAppearance, expectIconsVisible, expectReadable, paintWallpaper } from "./helpers/appearance";
import { importDemoWorks, openNav, signInAt } from "./helpers/lc15-pages";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r6");
test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });
test.beforeAll(() => { fs.mkdirSync(SHOTS_DIR, { recursive: true }); });

const CHIP = [".mp-files-root .mp-filter-chip[aria-pressed=\"true\"]"];
const BARE_TEXT = [".mp-page-title", ".mp-files-root .mp-breadcrumb-row"];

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
        await expectReadable(page, BARE_TEXT, `${wallpaper} brightness=${brightness} transparency=${transparency}`);
        const samples = await contrastSamples(page, CHIP);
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
  await expectReadable(page, BARE_TEXT, "@980");
  const samples = await contrastSamples(page, CHIP);
  for (const sample of samples) expect(sample.minimum, `${sample.selector}[${sample.index}] @980 min=${sample.minimum}`).toBeGreaterThanOrEqual(4.5);
  await page.screenshot({ path: path.join(SHOTS_DIR, "ui17-contrast-extreme-980.png") });
});

for (const width of [1440, 980]) {
  test(`ui74 empty state, counts, headings and captions stay >= 4.5:1 on a dark and a light wallpaper at ${width}`, async ({ page }) => {
    test.setTimeout(180_000);
    await signInAt(page, width, "library");
    await openNav(page, "影库");
    await expect(page.locator(".mp-empty-title")).toBeVisible();
    const wallpapers = {
      dark: await paintWallpaper(page, ["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)"),
      light: await paintWallpaper(page, ["#f3e3d3", "#dfe9f2"], "rgba(90, 70, 50, 0.35)"),
    };
    const html = page.locator("html");
    const everywhere = async (selectors: string[], state: string) => {
      for (const [name, src] of Object.entries(wallpapers)) {
        for (const transparency of [0, 50, 100]) {
          await applyAppearance(page, src, 100, transparency);
          await expect(html).toHaveAttribute("data-page-ink", name === "dark" ? "light" : "dark");
          await expectReadable(page, selectors, `${state} ${name} transparency=${transparency}`);
          if (transparency !== 0) await page.screenshot({ path: path.join(SHOTS_DIR, `ui74-${state}-${name}-t${transparency}-${width}.png`) });
        }
      }
    };
    await everywhere([".mp-page-title", ".mp-empty-title", ".mp-empty-desc"], "empty");

    await importDemoWorks(page, width);
    await everywhere([".mp-page-title", ".mp-page-meta", ".mp-library-shelf h2", ".mp-work-poster-code", ".mp-work-poster-title"], "works");
  });
}

// UI-80 / UI-82: glass over a dark wallpaper. Nothing here is a control with a light surface of its own.
const DARK_WALL = [["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)"] as const;
for (const width of [1440, 980]) {
  test(`ui80 text on glass is readable over a dark wallpaper at ${width}`, async ({ page }) => {
    test.setTimeout(120_000);
    await signInAt(page, width, "m7a");
    const html = page.locator("html");
    const own = (await page.locator(".mp-wallpaper-img").getAttribute("src"))!;
    const dark = await paintWallpaper(page, ...DARK_WALL);
    const frame = width === 1440 ? [".mp-sidebar .mp-nav-item"] : [];
    const readable = async (selectors: string[], where: string) => {
      await applyAppearance(page, dark, 100, 100);
      for (const name of ["data-glass-ink", "data-card-ink", "data-panel-card-ink"]) await expect(html).toHaveAttribute(name, "light");
      await expectReadable(page, selectors, `${where} dark`);
      await applyAppearance(page, own, 100, 100);
      await expect(html).not.toHaveAttribute("data-card-ink", "light");
      await expectReadable(page, selectors, `${where} default`);
      await applyAppearance(page, dark, 100, 100);
    };
    await readable([...frame, ".mp-file-card-name", ".mp-file-card-meta"], "files as cards");
    await page.getByRole("button", { name: "列表视图" }).click();
    await page.locator(".mp-file-row").nth(1).click();
    await readable([".mp-file-row .mp-file-row-name", ".mp-selection-header"], "files as a list");

    await signInAt(page, width, "library");
    await openNav(page, "影库");
    await importDemoWorks(page, width);
    await expect(page.locator(".mp-toast-text")).toBeVisible();
    await readable([".mp-toolbar .mp-toolbar-leading", ".mp-toast-text"], "toolbar and toast");
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "演员", exact: true }).click();
    const hoverAndFocus = async (selector: string) => {
      const target = page.locator(selector).first();
      await target.hover();
      await page.waitForTimeout(250);
      await expectReadable(page, [`${selector}:hover`], "hover");
      await target.focus();
      await page.mouse.move(2, 2);
      await page.waitForTimeout(250);
      await expectReadable(page, [`${selector}:focus`], "focus");
    };
    await hoverAndFocus(".mp-lib-actor");
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "标签", exact: true }).click();
    await hoverAndFocus(".mp-lib-tag-row");
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "作品", exact: true }).click();
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().dblclick();
    await expect(page.locator(".mp-work-reels")).toBeVisible();
    await hoverAndFocus(".mp-lib-trail button");
    await page.locator(".mp-work-reels").scrollIntoViewIfNeeded();
    await readable([".mp-work-reels"], "video rows");
  });
}

for (const width of [1440, 980]) {
  test(`ui84 selection, panel of the ball, path and copy button are readable over a dark wallpaper at ${width}`, async ({ page }) => {
    test.setTimeout(120_000);
    await signInAt(page, width, "m5b");
    const dark = await paintWallpaper(page, ...DARK_WALL);
    // [brightness, transparency]: at 50 a card is light while the thin glass is not.
    const settings = [[60, 50], [60, 100], [100, 100]] as const;
    await page.locator(".mp-file-card").nth(1).click();
    await expect(page.locator('.mp-selection-bar[data-open="true"]')).toBeVisible();
    for (const [brightness, transparency] of settings) {
      const where = `brightness=${brightness} transparency=${transparency}`;
      await applyAppearance(page, dark, brightness, transparency);
      await page.mouse.move(2, 2);
      await page.waitForTimeout(250);
      const selected = '.mp-file-card[aria-selected="true"]';
      await expectReadable(page, [".mp-selection-header", `${selected} .mp-file-card-name`, `${selected} .mp-file-card-meta`], where);
      await expectIconsVisible(page, [".mp-selection-bar"], where);
      // The pill is as light as a card there; the shadow of a light ink would hide a wrong choice, so it does not count.
      if (transparency === 50) for (const { minimum } of await contrastSamples(page, [".mp-selection-header > span"])) expect(minimum, where).toBeGreaterThanOrEqual(4.5);
      await page.screenshot({ path: path.join(SHOTS_DIR, `ui84-selection-b${brightness}-t${transparency}-${width}.png`) });
    }
    await page.keyboard.press("Escape");

    // Bright pictures under the panel of the ball.
    await page.addStyleTag({ content: ".mp-file-card { background: rgb(250 246 238) !important; }" });
    await page.locator(".mp-bubble-ball").hover();
    await expect(page.locator(".mp-bubble-panel")).toBeVisible();
    for (const [brightness, transparency] of settings) {
      await applyAppearance(page, dark, brightness, transparency);
      await page.waitForTimeout(250);
      await expectReadable(page, [".mp-bubble-panel"], `panel of the ball brightness=${brightness} transparency=${transparency}`);
      await page.screenshot({ path: path.join(SHOTS_DIR, `ui84-ball-b${brightness}-t${transparency}-${width}.png`) });
    }

    await signInAt(page, width, "library");
    await openNav(page, "影库");
    await importDemoWorks(page, width);
    await applyAppearance(page, dark, 100, 100);
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().dblclick();
    await expect(page.locator(".mp-lib-copy").first()).toBeAttached();
    await expectReadable(page, [".mp-lib-trail"], "work page");
    // It is there on hover and focus only.
    await page.locator(".mp-lib-copy").first().hover();
    await page.waitForTimeout(250);
    await expectIconsVisible(page, [".mp-lib-copy:hover"], "work page");
    await page.locator(".mp-back-btn").first().click();
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
    await page.locator(".mp-collection-overview-card").first().dblclick();
    await expect(page.locator(".mp-collection-breadcrumb")).toBeVisible();
    await expectReadable(page, [".mp-collection-breadcrumb"], "片单");
  });
}
