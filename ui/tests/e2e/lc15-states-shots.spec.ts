import fs from "node:fs";
import path from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { expectReadable } from "./helpers/appearance";

// UI-19: screenshots of this round keep the app's own scrollbars visible.
test.use({
  locale: "zh-CN",
  timezoneId: "Asia/Singapore",
  deviceScaleFactor: 1,
  launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] },
});

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-states");
const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
] as const;
type Viewport = (typeof VIEWPORTS)[number];

const LOADING_COPY = "正在加载…";
const OVERFLOW_TOLERANCE = 1;
const MIN_TEXT_CONTRAST = 4.5;

type AppearanceId = "light" | "t100" | "t0" | "l60b24" | "washi" | "rt";
const APPEARANCES: readonly AppearanceId[] = ["light", "t100", "t0", "l60b24", "washi", "rt"];

test.beforeAll(() => {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
});

function shotPath(pageName: string, state: string, width: number): string {
  return path.join(SHOTS_DIR, `${pageName}-${state}-${width}.png`);
}

async function snap(page: Page, pageName: string, state: string, width: number): Promise<void> {
  await page.screenshot({ path: shotPath(pageName, state, width), animations: "disabled" });
}

async function gotoPreview(
  page: Page,
  viewport: Viewport,
  scenario: string,
  options: { delayMs?: number; extra?: string } = {},
): Promise<void> {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion: "reduce" });
  const delayMs = options.delayMs ?? 0;
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=${delayMs}${options.extra ?? ""}`);
}

async function signIn(page: Page): Promise<void> {
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function signInWithRows(page: Page): Promise<void> {
  await signIn(page);
  await expect(page.getByRole("option").first()).toBeVisible();
}

function mainNav(page: Page): Locator {
  return page.getByRole("navigation", { name: "主导航" });
}

/**
 * `reads` names port methods that stay open or fail from the start. The reload after the import asks for all
 * entity lists at once, so a switch for the first call would be used up before a segment is opened.
 */
async function importLibraryWorks(page: Page, viewport: Viewport, reads: { hold?: string[]; fail?: string[] }): Promise<void> {
  await gotoPreview(page, viewport, "library");
  await page.evaluate(({ hold, fail }) => {
    // The app opens the segment of the last visit; every import here starts on 作品.
    localStorage.clear();
    globalThis.previewHolding = hold;
    globalThis.previewFailing = fail;
  }, reads);
  await signInWithRows(page);
  await mainNav(page).getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
  if (viewport.width <= 1120) {
    await page.getByRole("button", { name: "管理影库文件夹", exact: true }).click();
    await page.getByRole("menuitem", { name: "导入影库文件夹…", exact: true }).click();
  } else {
    await page.getByRole("button", { name: "导入影库文件夹…", exact: true }).click();
  }
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await expect(dialog).toBeVisible();
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.getByText("40 部作品", { exact: true })).toBeVisible({ timeout: 20_000 });
}

async function signInSecondDemoAccount(page: Page): Promise<void> {
  await page.getByRole("button", { name: /账号与存储空间/ }).click();
  const account = page.getByRole("dialog", { name: "账号与安全" });
  await expect(account).toBeVisible();
  await account.getByRole("button", { name: "退出当前账号", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "退出登录？" });
  await expect(confirm).toBeVisible();
  await confirm.getByRole("button", { name: "退出登录", exact: true }).click();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.getByRole("option").first()).toBeVisible();
}

async function expectNoHorizontalOverflow(page: Page, label: string): Promise<void> {
  const metrics = await page.evaluate(() => {
    const root = document.documentElement;
    const shell = document.querySelector<HTMLElement>(".mp-shell");
    const shellBox = shell?.getBoundingClientRect();
    return {
      documentScrollWidth: root.scrollWidth,
      documentClientWidth: root.clientWidth,
      innerWidth: window.innerWidth,
      shellRight: shellBox ? shellBox.right : null,
    };
  });
  expect.soft(
    metrics.documentScrollWidth,
    `${label}: document horizontal overflow (${metrics.documentScrollWidth} > ${metrics.documentClientWidth})`,
  ).toBeLessThanOrEqual(metrics.documentClientWidth + OVERFLOW_TOLERANCE);
  if (metrics.shellRight !== null) {
    expect.soft(
      metrics.shellRight,
      `${label}: shell right edge ${metrics.shellRight} > viewport ${metrics.innerWidth}`,
    ).toBeLessThanOrEqual(metrics.innerWidth + OVERFLOW_TOLERANCE);
  }
}

type ContrastSample = {
  selector: string;
  index: number;
  textIndex: number;
  color: string;
  x: number;
  y: number;
  width: number;
  height: number;
};

type ContrastResult = {
  selector: string;
  index: number;
  textIndex: number;
  minimum: number;
};

/** Measures the worst composited pixel under each visible text run (DESIGN.md 4.5:1). */
async function expectMinTextContrast(page: Page, targets: string[], label: string): Promise<void> {
  // UI-74: light ink on the wallpaper stands in its own shadow, so it is measured under its letters, not beside them.
  const shadowed = await page.evaluate((all) => all.filter((selector) => {
    const element = document.querySelector(selector);
    return element !== null && getComputedStyle(element).textShadow !== "none";
  }), targets);
  if (shadowed.length > 0) await expectReadable(page, shadowed, label);
  const selectors = targets.filter((selector) => !shadowed.includes(selector));
  const samples = await page.evaluate((targets): ContrastSample[] => {
    const result: ContrastSample[] = [];
    // A row at the edge of a scroll area is painted only as far as that area reaches; below it the
    // picture shows what lies behind the dialog.
    const visibleBox = (element: HTMLElement) => {
      const box = { left: 0, top: 0, right: window.innerWidth, bottom: window.innerHeight };
      for (let node: HTMLElement | null = element; node && node !== document.body; node = node.parentElement) {
        const style = getComputedStyle(node);
        // Text in a line clips nothing, and its client box is empty.
        if (style.display === "inline" || style.display === "contents") continue;
        const area = node.getBoundingClientRect();
        if (style.overflowX !== "visible") {
          box.left = Math.max(box.left, area.left + node.clientLeft);
          box.right = Math.min(box.right, area.left + node.clientLeft + node.clientWidth);
        }
        if (style.overflowY !== "visible") {
          box.top = Math.max(box.top, area.top + node.clientTop);
          box.bottom = Math.min(box.bottom, area.top + node.clientTop + node.clientHeight);
        }
        if (style.position === "fixed") break;
      }
      return box;
    };
    for (const selector of targets) {
      const elements = Array.from(document.querySelectorAll<HTMLElement>(selector));
      elements.forEach((element, index) => {
        const style = getComputedStyle(element);
        if (style.visibility === "hidden" || style.display === "none" || Number(style.opacity) === 0) return;
        const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
        let textIndex = 0;
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
          const text = node.textContent?.trim();
          const parent = node.parentElement;
          if (!text || !parent) continue;
          const parentStyle = getComputedStyle(parent);
          if (
            parentStyle.visibility === "hidden"
            || parentStyle.display === "none"
            || Number(parentStyle.opacity) === 0
          ) continue;
          const range = document.createRange();
          range.selectNodeContents(node);
          const clip = visibleBox(parent);
          for (const raw of Array.from(range.getClientRects())) {
            if (raw.width < 1 || raw.height < 1) continue;
            const left = Math.ceil(Math.max(clip.left, raw.left));
            const top = Math.ceil(Math.max(clip.top, raw.top));
            const right = Math.floor(Math.min(clip.right, raw.right));
            const bottom = Math.floor(Math.min(clip.bottom, raw.bottom));
            if (right - left < 1 || bottom - top < 1) continue;
            const hit = document.elementFromPoint((left + right) / 2, (top + bottom) / 2);
            if (!hit || !(hit === parent || hit.contains(parent) || parent.contains(hit))) continue;
            result.push({
              selector,
              index,
              textIndex,
              color: parentStyle.color,
              x: left,
              y: top,
              width: right - left,
              height: bottom - top,
            });
            textIndex += 1;
          }
        }
      });
    }
    return result;
  }, selectors);

  for (const selector of selectors) {
    expect.soft(
      samples.some((sample) => sample.selector === selector),
      `${label}: no visible text sample for ${selector}`,
    ).toBe(true);
  }
  if (samples.length === 0) return;

  const styleHandle = await page.addStyleTag({
    content: `${selectors.join(",")} { color: transparent !important; }`,
  });
  const png = await page.screenshot({ animations: "disabled" });
  await styleHandle.evaluate((node) => node.parentNode?.removeChild(node));

  const results = await page.evaluate(
    async ({ pngUrl, input }): Promise<ContrastResult[]> => {
      const image = new Image();
      image.src = pngUrl;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d");
      if (!context) return [];
      context.drawImage(image, 0, 0);
      const luminance = (rgb: readonly number[]): number => {
        const linear = (channel: number): number => {
          const srgb = channel / 255;
          return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
        };
        return 0.2126 * linear(rgb[0]!) + 0.7152 * linear(rgb[1]!) + 0.0722 * linear(rgb[2]!);
      };
      return input.map((sample) => {
        const foreground = luminance(
          (sample.color.match(/[\d.]+/g) ?? ["0", "0", "0"]).slice(0, 3).map(Number),
        );
        const pixels = context.getImageData(sample.x, sample.y, sample.width, sample.height).data;
        let minimum = 21;
        for (let i = 0; i < pixels.length; i += 4) {
          const background = luminance([pixels[i]!, pixels[i + 1]!, pixels[i + 2]!]);
          const ratio = (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05);
          if (ratio < minimum) minimum = ratio;
        }
        return {
          selector: sample.selector,
          index: sample.index,
          textIndex: sample.textIndex,
          minimum,
        };
      });
    },
    { pngUrl: `data:image/png;base64,${png.toString("base64")}`, input: samples },
  );

  for (const result of results) {
    expect.soft(
      result.minimum,
      `${label}: ${result.selector}[${result.index}:${result.textIndex}] contrast ${result.minimum.toFixed(2)}:1`,
    ).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST);
  }
}

/** UI-46: what stands above the state differs only here, so only these have a height of their own. */
function placeGroup(pageName: string, state: string): string {
  if (state !== "empty") return pageName;
  // A folder has the row with its path above the state, the root has not.
  if (pageName === "files") return "files, inside a folder";
  // Without works the library shows no filter row, and all segments show the same landing.
  return pageName.startsWith("library-") ? "library landing" : pageName;
}

/** Height of the first state seen per page and width; the file runs in order in one worker. */
const stateHeights = new Map<string, { label: string; centerY: number }>();

/** UI-46: one state, in the middle of the page column, at the same height as the other states of its page. */
async function expectStatePlace(page: Page, pageName: string, state: string, width: number, label: string): Promise<void> {
  const place = await page.evaluate(() => {
    const regions = Array.from(document.querySelectorAll<HTMLElement>(".mp-page-slot .mp-empty-region"))
      .filter((node) => node.getClientRects().length > 0);
    const block = regions[0]?.firstElementChild;
    const column = regions[0]?.closest(".mp-collections-content, .mp-page-slot")?.getBoundingClientRect();
    const scroll = document.querySelector('[data-testid="content-scroll"]')?.getBoundingClientRect();
    if (!block || !column || !scroll) return { regions: regions.length };
    // The visible parts (icon, texts, button or spinner), not the box that stretches around them.
    const parts = Array.from(block.children, (child) => child.getBoundingClientRect());
    return {
      regions: regions.length,
      centerX: (Math.min(...parts.map((part) => part.left)) + Math.max(...parts.map((part) => part.right))) / 2,
      centerY: (Math.min(...parts.map((part) => part.top)) + Math.max(...parts.map((part) => part.bottom))) / 2,
      columnX: (column.left + column.right) / 2,
      areaTop: scroll.top,
      areaHeight: scroll.height,
    };
  });
  expect(place.regions, `${label}: page-level states on screen`).toBe(1);
  if (place.centerX === undefined) throw new Error(`${label}: the state has no page column`);
  expect.soft(Math.abs(place.centerX - place.columnX), `${label}: distance from the middle of the column`).toBeLessThanOrEqual(2);
  const height = (place.centerY - place.areaTop) / place.areaHeight;
  expect.soft(height, `${label}: the state stands at the top`).toBeGreaterThan(0.4);
  // UI-83: the path row stands 8 px further from the title below it, and the state with it.
  expect.soft(height, `${label}: the state stands at the bottom`).toBeLessThan(0.67);
  const key = `${placeGroup(pageName, state)} @ ${width}`;
  const first = stateHeights.get(key);
  if (!first) stateHeights.set(key, { label, centerY: place.centerY });
  else expect.soft(Math.abs(place.centerY - first.centerY), `${label}: other height than ${first.label}`).toBeLessThanOrEqual(2);
}

async function capture(
  page: Page,
  pageName: string,
  state: string,
  viewport: Viewport,
  contrastSelectors: string[],
  label: string,
): Promise<void> {
  await expectNoHorizontalOverflow(page, label);
  if (/empty|loading|error|locked/.test(state)) await expectStatePlace(page, pageName, state, viewport.width, label);
  if (contrastSelectors.length > 0) await expectMinTextContrast(page, contrastSelectors, label);
  await snap(page, pageName, state, viewport.width);
}

async function openAppearanceSettings(page: Page) {
  const trigger = page.getByRole("button", { name: "设置", exact: true });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "外观", exact: true }).click();
  await expect(dialog.getByRole("slider", { name: "界面透明度" })).toBeVisible();
  return { trigger, dialog };
}

async function configureAppearance(
  page: Page,
  appearance: AppearanceId,
  beforeWallpaperSrc: string | null,
) {
  const handles = await openAppearanceSettings(page);
  const { dialog } = handles;
  const transparency = dialog.getByRole("slider", { name: "界面透明度" });
  const brightness = dialog.getByRole("slider", { name: "背景亮度" });
  const blur = dialog.getByRole("slider", { name: "背景模糊" });

  if (appearance === "light") {
    await expect(transparency).toHaveValue("50");
    await expect(brightness).toHaveValue("100");
    await expect(blur).toHaveValue("0");
    await expect(dialog.getByRole("button", { name: "纸艺层叠（默认）" })).toHaveAttribute("aria-pressed", "true");
    await expect(dialog).not.toContainText("深色");
  }
  if (appearance === "t100") {
    await transparency.fill("100");
    await transparency.dispatchEvent("change");
    await expect(transparency).toHaveValue("100");
    await expect(page.locator("html")).toHaveCSS("--glass-alpha-scale", "0.35");
    await expect(page.locator("html")).toHaveAttribute("data-glass-thin", "true");
  }
  if (appearance === "t0") {
    await transparency.fill("0");
    await transparency.dispatchEvent("change");
    await expect(transparency).toHaveValue("0");
    await expect(page.locator("html")).toHaveCSS("--glass-alpha-scale", "1.6");
    await expect(page.locator("html")).not.toHaveAttribute("data-glass-thin", "true");
  }
  if (appearance === "l60b24") {
    await brightness.fill("60");
    await brightness.dispatchEvent("change");
    await expect(brightness).toHaveValue("60");
    await blur.fill("24");
    await blur.dispatchEvent("change");
    await expect(blur).toHaveValue("24");
    await expect(page.locator(".mp-shell")).toHaveCSS("--wallpaper-blur", "24px");
    await expect(page.locator(".mp-shell")).toHaveCSS("--wallpaper-brightness", "60%");
  }
  if (appearance === "washi") {
    const tile = dialog.getByRole("button", { name: "金箔和纸" });
    await tile.click();
    await expect(tile).toHaveAttribute("aria-pressed", "true");
    await expect.poll(async () => {
      const next = await page.locator(".mp-wallpaper-img").getAttribute("src");
      return Boolean(next) && next !== beforeWallpaperSrc;
    }).toBe(true);
  }
  if (appearance === "rt") {
    await expect(transparency).toBeDisabled();
    await expect(dialog.getByText("已开启系统“降低透明度”，界面透明度不可调整")).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("data-reduced-transparency", "true");
  }

  expect(await page.evaluate(() => getComputedStyle(document.documentElement).colorScheme)).toBe("light");
  return handles;
}

async function closeSettings(
  page: Page,
  trigger: Locator,
  options: { checkFocusRing?: boolean } = {},
): Promise<void> {
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "设置" })).toHaveCount(0);
  await expect(trigger).toBeFocused();
  if (options.checkFocusRing) {
    // Keyboard modality guarantees :focus-visible after the dialog returns focus.
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
    await expect(trigger).toBeFocused();
    const ring = await trigger.evaluate((element) => {
      const style = getComputedStyle(element);
      return { style: style.outlineStyle, width: Number.parseFloat(style.outlineWidth) };
    });
    expect.soft(ring.style, "settings trigger focus ring style").not.toBe("none");
    expect.soft(ring.width, "settings trigger focus ring width").toBeGreaterThanOrEqual(2);
  }
}

async function openCinemaWall(page: Page, viewport: Viewport, appearance: AppearanceId): Promise<void> {
  await gotoPreview(page, viewport, "col3-cinema", {
    extra: appearance === "rt" ? "&rt=1" : "",
  });
  await signIn(page);
  await mainNav(page).getByRole("button", { name: "影库", exact: true }).click();
  const segments = page.getByRole("group", { name: "影库分段" });
  await segments.getByRole("button", { name: "片单", exact: true }).click();
  await expect(page.getByRole("heading", { name: "全部片单", exact: true })).toBeVisible();
  const stage = page.locator(".mp-cinema-stage");
  const shelf = stage.getByRole("button", { name: /^私人影库 .*部作品/ });
  await expect(shelf).toBeVisible();
  const beforeWallpaper = await page.locator(".mp-wallpaper-img").getAttribute("src");
  const { trigger } = await configureAppearance(page, appearance, beforeWallpaper);
  await closeSettings(page, trigger);
  await shelf.dblclick();
  await expect(stage.getByRole("heading", { name: "私人影库", exact: true, level: 2 })).toBeVisible();
  await expect(stage.locator(".mp-work-poster-card").first()).toBeVisible();
  await expect(stage.locator(".mp-work-poster img").first()).toBeVisible();
}

for (const viewport of VIEWPORTS) {
  const tag = `@ ${viewport.width}x${viewport.height}`;

  test(`A files: empty, loading, error ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);

    // "normal" cuts the first list to four rows; "m4-writes" shows the empty folder of the fixtures.
    await gotoPreview(page, viewport, "m4-writes");
    await signInWithRows(page);
    await page.getByRole("option", { name: /空归档夹/ }).dblclick();
    await expect(page.getByRole("heading", { name: "空归档夹", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "此文件夹为空", exact: true })).toBeVisible();
    await expect(page.getByText("当前目录下没有可显示的文件或子文件夹。", { exact: true })).toBeVisible();
    await capture(
      page, "files", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc"], `files empty ${tag}`,
    );

    await gotoPreview(page, viewport, "normal", { delayMs: 1500 });
    await signIn(page);
    await expect(page.locator(".mp-files-loading-placeholder").getByRole("status", { name: LOADING_COPY }))
      .toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await capture(page, "files", "loading", viewport, [".mp-page-title"], `files loading ${tag}`);

    await gotoPreview(page, viewport, "root-fail-once");
    await signIn(page);
    await expect(page.getByRole("heading", { name: "暂时无法读取此目录", exact: true })).toBeVisible();
    await expect(page.getByText("读取目录内容失败，请重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "files", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `files error ${tag}`,
    );
  });

  test(`A recent and starred: loading, error ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);

    for (const facet of [
      { label: "最近添加", pageName: "recent" },
      { label: "已加星标", pageName: "starred" },
    ] as const) {
      await gotoPreview(page, viewport, "m7a", { extra: "&facetListDelayMs=4000" });
      await signInWithRows(page);
      await mainNav(page).getByRole("button", { name: facet.label, exact: true }).click();
      await expect(page.getByRole("heading", { name: facet.label, exact: true })).toBeVisible();
      await expect(page.locator(".mp-files-loading-placeholder").getByRole("status", { name: LOADING_COPY }))
        .toBeVisible();
      await capture(
        page, facet.pageName, "loading", viewport,
        [".mp-page-title"], `${facet.pageName} loading ${tag}`,
      );
    }

    for (const facet of [
      { label: "最近添加", pageName: "recent" },
      { label: "已加星标", pageName: "starred" },
    ] as const) {
      await gotoPreview(page, viewport, "m7a", { extra: "&facetFail=initial" });
      await signInWithRows(page);
      await mainNav(page).getByRole("button", { name: facet.label, exact: true }).click();
      await expect(page.getByRole("heading", { name: facet.label, exact: true })).toBeVisible();
      await expect(page.getByRole("heading", { name: "暂时无法读取此目录", exact: true })).toBeVisible();
      await expect(page.getByText("读取目录内容失败，请重试。", { exact: true })).toBeVisible();
      await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
      await capture(
        page, facet.pageName, "error", viewport,
        [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `${facet.pageName} error ${tag}`,
      );
    }
  });

  test(`A recent and starred: empty on the second demo account ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "m7b");
    await signInWithRows(page);
    await signInSecondDemoAccount(page);

    await mainNav(page).getByRole("button", { name: "最近添加", exact: true }).click();
    await expect(page.getByRole("heading", { name: "最近添加", exact: true })).toBeVisible();
    await expect(page.getByRole("option").first()).toBeVisible();
    await page.getByRole("button", { name: "视频", exact: true }).click();
    await expect(page.getByRole("heading", { name: "没有符合筛选的文件", exact: true })).toBeVisible();
    await expect(page.getByText("换一个筛选条件试试。", { exact: true })).toBeVisible();
    await capture(
      page, "recent", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `recent empty ${tag}`,
    );

    await mainNav(page).getByRole("button", { name: "已加星标", exact: true }).click();
    await expect(page.getByRole("heading", { name: "已加星标", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "暂无星标文件", exact: true })).toBeVisible();
    await expect(page.getByText("给文件加星标后会显示在这里。", { exact: true })).toBeVisible();
    await capture(
      page, "starred", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `starred empty ${tag}`,
    );
  });

  test(`A library segments and collections: empty ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "m7b");
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "影库", exact: true }).click();
    await expect(page.getByRole("heading", { name: "影库里还没有作品", exact: true })).toBeVisible();
    await expect(page.getByText(/选择存放作品的云盘文件夹/)).toBeVisible();
    await capture(
      page, "library-works", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `library works empty ${tag}`,
    );

    const segments = page.getByRole("group", { name: "影库分段" });
    for (const segment of [
      { label: "演员", pageName: "library-actors" },
      { label: "系列", pageName: "library-series" },
      { label: "厂商", pageName: "library-studios" },
      { label: "标签", pageName: "library-tags" },
    ] as const) {
      await segments.getByRole("button", { name: segment.label, exact: true }).click();
      // LC-49: without works every segment shows the landing with the way to the first import.
      await expect(page.getByRole("heading", { name: "影库里还没有作品", exact: true })).toBeVisible();
      await expect(page.getByRole("heading", { name: "还没有可显示的条目", exact: true })).toHaveCount(0);
      await capture(
        page, segment.pageName, "empty", viewport,
        [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `${segment.pageName} empty ${tag}`,
      );
    }

    await segments.getByRole("button", { name: "片单", exact: true }).click();
    await expect(page.getByRole("heading", { name: "还没有本地片单", exact: true })).toBeVisible();
    await expect(page.getByText("创建片单，开始整理你的项目。", { exact: true })).toBeVisible();
    await capture(
      page, "collections", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `collections empty ${tag}`,
    );
  });

  test(`A transfers: empty download and upload queues ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "m7b");
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: /^传输/, exact: false }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();

    await expect(page.getByRole("heading", { name: "暂无未完成下载", exact: true })).toBeVisible();
    await expect(page.getByText("从云盘下载的文件会显示在这里。", { exact: true })).toBeVisible();
    await capture(
      page, "transfers-download", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `transfers download empty ${tag}`,
    );

    await page.getByRole("button", { name: "已完成", exact: true }).click();
    await expect(page.getByRole("heading", { name: "暂无已完成的下载", exact: true })).toBeVisible();
    await expect(page.getByText("下载完成的任务会显示在这里。", { exact: true })).toBeVisible();
    await capture(
      page, "transfers-download", "empty-completed", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `transfers completed empty ${tag}`,
    );

    await page.getByRole("group", { name: "传输队列" })
      .getByRole("button", { name: "本地上传", exact: true }).click();
    await expect(page.getByRole("heading", { name: "暂无上传任务", exact: true })).toBeVisible();
    await expect(page.getByText("从文件页选择需要上传的文件或文件夹。", { exact: true })).toBeVisible();
    await capture(
      page, "transfers-upload", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `transfers upload empty ${tag}`,
    );
  });

  test(`A trash: empty ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "m4-writes");
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "回收站", exact: true }).click();
    await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
    await expect(page.getByRole("option").first()).toBeVisible();
    await page.getByRole("button", { name: "清空回收站", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "清空回收站" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "清空回收站", exact: true }).click();
    await expect(page.getByRole("heading", { name: "回收站为空", exact: true })).toBeVisible();
    await expect(page.getByText("回收站中没有可恢复或删除的项目。", { exact: true })).toBeVisible();
    await capture(
      page, "trash", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `trash empty ${tag}`,
    );
  });

  test(`A shares: empty after revoking the active filter ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "m7a");
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "我的分享", exact: true }).click();
    await expect(page.getByRole("heading", { name: "我的分享", exact: true })).toBeVisible();
    const table = page.getByRole("table", { name: "分享列表" });
    await expect(table.getByRole("row").first()).toBeVisible();
    await page.getByRole("button", { name: /^有效/ }).click();
    await expect(table.getByRole("row")).toHaveCount(3);
    await page.getByRole("button", { name: "全选", exact: true }).click();
    const bar = page.locator('.mp-selection-bar[data-open="true"]');
    await expect(bar).toBeVisible();
    await bar.getByRole("button", { name: "取消分享", exact: true }).click();
    const confirm = page.getByRole("dialog", { name: "取消 2 个分享？" });
    await expect(confirm).toBeVisible();
    await confirm.getByRole("button", { name: "取消分享", exact: true }).click();
    await expect(page.getByRole("heading", { name: "暂无分享", exact: true })).toBeVisible();
    await expect(page.getByText("当前筛选下没有分享链接。", { exact: true })).toBeVisible();
    await capture(
      page, "shares", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `shares empty ${tag}`,
    );
  });

  test(`A history: empty and error ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "history-empty");
    await signIn(page);
    await mainNav(page).getByRole("button", { name: "播放历史", exact: true }).click();
    await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "暂无播放历史", exact: true })).toBeVisible();
    await expect(page.getByText("播放过的视频会出现在这里", { exact: true })).toBeVisible();
    await capture(
      page, "history", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `history empty ${tag}`,
    );

    await gotoPreview(page, viewport, "history-error");
    await signIn(page);
    await mainNav(page).getByRole("button", { name: "播放历史", exact: true }).click();
    await expect(page.getByRole("heading", { name: "播放历史加载失败", exact: true })).toBeVisible();
    await expect(page.getByText("无法读取播放历史，请重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "history", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `history error ${tag}`,
    );
  });

  test(`A search results: empty, loading, error ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    const field = () => page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });

    await gotoPreview(page, viewport, "m7a");
    await signIn(page);
    await field().fill("zzz-不存在");
    await field().press("Enter");
    await expect(page.getByRole("heading", { name: "“zzz-不存在” 的搜索结果", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "没有匹配结果", exact: true })).toBeVisible();
    await expect(page.getByText("换一个关键词或筛选条件试试。", { exact: true })).toBeVisible();
    await capture(
      page, "search", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `search empty ${tag}`,
    );

    await gotoPreview(page, viewport, "m7a", { extra: "&searchDelayMs=4000" });
    await signIn(page);
    await field().fill("海边");
    await field().press("Enter");
    await expect(page.getByRole("heading", { name: "“海边” 的搜索结果", exact: true })).toBeVisible();
    await expect(page.locator(".mp-search-results").getByRole("status", { name: LOADING_COPY })).toBeVisible();
    await capture(page, "search", "loading", viewport, [".mp-page-title"], `search loading ${tag}`);

    await gotoPreview(page, viewport, "m7a", { extra: "&searchState=failed" });
    await signIn(page);
    await field().fill("海边");
    await field().press("Enter");
    await expect(page.getByRole("heading", { name: "索引建立失败：网络错误", exact: true })).toBeVisible();
    await expect(page.getByText("索引不可用，暂时没有可搜索的结果。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "search", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `search error ${tag}`,
    );
  });

  test(`A duplicates: empty ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "duplicates");
    await signInWithRows(page);
    await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "在此文件夹中查重", exact: true }).click();
    await expect(page.getByRole("heading", { name: "重复文件", exact: true })).toBeVisible();
    const view = page.getByRole("region", { name: "重复文件" });
    await expect(view.getByText("旅行原片.jpg").first()).toBeVisible();
    await view.getByRole("group", { name: "类型" }).getByRole("button", { name: "音频", exact: true }).click();
    await expect(page.getByRole("heading", { name: "没有找到重复文件", exact: true })).toBeVisible();
    await expect(page.getByText("可调整类型或最小大小筛选条件。", { exact: true })).toBeVisible();
    await capture(
      page, "duplicates", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `duplicates empty ${tag}`,
    );
  });

  test(`A archive preview: locked (empty/loading/error have no preview path) ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    await gotoPreview(page, viewport, "m5b");
    await signInWithRows(page);
    await page.getByRole("option", { name: /剪辑工程模板\.zip/ }).dblclick();
    const password = page.getByRole("dialog", { name: "在线解压 · 需要密码" });
    await expect(password).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(password).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "该压缩包已加密", exact: true })).toBeVisible();
    await expect(page.getByText("输入密码后才能预览和解压，密码不会保存。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "输入密码", exact: true })).toBeVisible();
    // UI-49: the page took the focus when the dialog closed; no frame around its whole content.
    const slot = page.locator("main.mp-page-slot");
    await expect(slot).toBeFocused();
    await expect(slot).toHaveCSS("outline-style", "none");
    await capture(
      page, "archive", "locked", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `archive locked ${tag}`,
    );
  });

  test(`C library: loading ${tag}`, async ({ page }) => {
    test.setTimeout(120_000);
    await gotoPreview(page, viewport, "m7b", { extra: "&libraryDelayMs=8000" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "影库", exact: true }).click();
    await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
    await expect(page.getByRole("status", { name: "正在更新影库…" })).toBeVisible();
    await capture(
      page, "library-works", "loading", viewport,
      [".mp-page-title"], `library works loading ${tag}`,
    );

    const segments = [
      { label: "演员", pageName: "library-actors" },
      { label: "系列", pageName: "library-series" },
      { label: "厂商", pageName: "library-studios" },
      { label: "标签", pageName: "library-tags" },
    ] as const;
    for (const segment of segments) {
      // The landing takes the place of the segments, so the library scenario imports its two demo roots first.
      await importLibraryWorks(page, viewport, { hold: ["entitiesPage"] });
      await page.getByRole("group", { name: "影库分段" })
        .getByRole("button", { name: segment.label, exact: true }).click();
      await expect(page.locator(".mp-library-content").getByRole("status", { name: LOADING_COPY })).toBeVisible();
      await capture(
        page, segment.pageName, "loading", viewport,
        [".mp-page-title"], `${segment.pageName} loading ${tag}`,
      );
    }
  });

  test(`C library: works and entity errors ${tag}`, async ({ page }) => {
    test.setTimeout(120_000);
    // LC-49: a failed first works read with nothing to show is the shared error state
    // with 重试, never 影库里还没有作品. ui/src gets this error surface in a later round.
    await gotoPreview(page, viewport, "m7b", { extra: "&libraryFail=works" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "影库", exact: true }).click();
    await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
    await expect(page.locator(".mp-error-state")).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "影库里还没有作品", exact: true })).toHaveCount(0);
    await capture(
      page, "library-works", "error", viewport,
      [".mp-error-state .mp-empty-title", ".mp-error-state .mp-empty-desc", ".mp-page-title"],
      `library works error ${tag}`,
    );

    for (const segment of [
      { label: "演员", pageName: "library-actors" },
      { label: "系列", pageName: "library-series" },
      { label: "厂商", pageName: "library-studios" },
      { label: "标签", pageName: "library-tags" },
    ] as const) {
      await importLibraryWorks(page, viewport, { fail: ["entitiesPage"] });
      await page.getByRole("group", { name: "影库分段" })
        .getByRole("button", { name: segment.label, exact: true }).click();
      // LC-49/U3: nothing was ever read, so this is the shared error state, not a notice above rows.
      const state = page.locator(".mp-library-content .mp-error-state");
      await expect(state).toContainText("加载失败");
      await expect(state).not.toHaveClass(/mp-error-state--inline/);
      await expect(state.getByRole("button", { name: "重试", exact: true })).toBeVisible();
      await capture(
        page, segment.pageName, "error", viewport,
        [".mp-error-state .mp-empty-title", ".mp-page-title"],
        `${segment.pageName} error ${tag}`,
      );
    }
  });

  test(`C collections: loading and error ${tag}`, async ({ page }) => {
    test.setTimeout(120_000);
    // LC-49: the first 片单 read still open is the shared loading state, never
    // 还没有本地片单. ui/src gets this loading state in a later round.
    await gotoPreview(page, viewport, "m7b", { extra: "&collectionsDelayMs=8000" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("group", { name: "影库分段" })
      .getByRole("button", { name: "片单", exact: true }).click();
    await expect(page.getByRole("status", { name: LOADING_COPY })).toBeVisible();
    await expect(page.getByRole("heading", { name: "还没有本地片单", exact: true })).toHaveCount(0);
    await capture(
      page, "collections", "loading", viewport,
      [".mp-page-title"], `collections loading ${tag}`,
    );

    // LC-49: a failed first 片单 read with nothing to show is the shared error state
    // with 重试, never 还没有本地片单.
    await gotoPreview(page, viewport, "m7b");
    await page.evaluate(() => { globalThis.previewFailing = ["listTree"]; });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("group", { name: "影库分段" })
      .getByRole("button", { name: "片单", exact: true }).click();
    await expect(page.locator(".mp-error-state")).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "还没有本地片单", exact: true })).toHaveCount(0);
    await capture(
      page, "collections", "error", viewport,
      [".mp-error-state .mp-empty-title", ".mp-error-state .mp-empty-desc", ".mp-page-title"],
      `collections error ${tag}`,
    );
  });

  test(`C transfers: loading and error ${tag}`, async ({ page }) => {
    test.setTimeout(150_000);
    await gotoPreview(page, viewport, "m7b", { extra: "&transferListDelayMs=8000" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: /^传输/, exact: false }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await expect(page.getByRole("status", { name: "正在读取传输任务" })).toBeVisible();
    await capture(
      page, "transfers-download", "loading", viewport,
      [".mp-page-title"], `transfers download loading ${tag}`,
    );

    await page.getByRole("group", { name: "传输队列" })
      .getByRole("button", { name: "本地上传", exact: true }).click();
    await expect(page.getByRole("status", { name: "正在读取传输任务" })).toBeVisible();
    await capture(
      page, "transfers-upload", "loading", viewport,
      [".mp-page-title"], `transfers upload loading ${tag}`,
    );

    // The one failure fires at the end of transferListDelayMs while the page listens;
    // 重试 reconnects and succeeds.
    await gotoPreview(page, viewport, "m7b", { extra: "&transferListFail=initial&transferListDelayMs=5000" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: /^传输/, exact: false }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "暂时无法读取传输任务", exact: true }))
      .toBeVisible({ timeout: 12_000 });
    await expect(page.getByText("下载进度同步失败，请重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "transfers-download", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `transfers download error ${tag}`,
    );

    await gotoPreview(page, viewport, "m7b", { extra: "&transferListFail=initial&transferListDelayMs=5000" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: /^传输/, exact: false }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await page.getByRole("group", { name: "传输队列" })
      .getByRole("button", { name: "本地上传", exact: true }).click();
    await expect(page.getByRole("heading", { name: "暂时无法读取传输任务", exact: true }))
      .toBeVisible({ timeout: 12_000 });
    await expect(page.getByText("上传进度同步失败，请重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "transfers-upload", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `transfers upload error ${tag}`,
    );
  });

  test(`C trash: loading and error ${tag}`, async ({ page }) => {
    test.setTimeout(120_000);
    await gotoPreview(page, viewport, "m4-writes", { extra: "&trashListDelayMs=8000" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "回收站", exact: true }).click();
    await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
    await expect(page.locator(".mp-empty-region").getByRole("status", { name: "正在读取回收站" })).toBeVisible();
    await capture(
      page, "trash", "loading", viewport,
      [".mp-page-title"], `trash loading ${tag}`,
    );

    await gotoPreview(page, viewport, "m4-writes", { extra: "&trashListFail=initial" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "回收站", exact: true }).click();
    await expect(page.getByRole("heading", { name: "暂时无法读取回收站", exact: true })).toBeVisible();
    await expect(page.getByText("读取回收站失败，请重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "trash", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `trash error ${tag}`,
    );
  });

  test(`C shares: loading and error ${tag}`, async ({ page }) => {
    test.setTimeout(120_000);
    await gotoPreview(page, viewport, "m7a", { extra: "&shareListDelayMs=8000" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "我的分享", exact: true }).click();
    await expect(page.getByRole("heading", { name: "我的分享", exact: true })).toBeVisible();
    await expect(page.locator(".mp-empty-region").getByRole("status", { name: "正在读取分享…" })).toBeVisible();
    await capture(
      page, "shares", "loading", viewport,
      [".mp-page-title"], `shares loading ${tag}`,
    );

    await gotoPreview(page, viewport, "m7a", { extra: "&shareListFail=initial" });
    await signInWithRows(page);
    await mainNav(page).getByRole("button", { name: "我的分享", exact: true }).click();
    await expect(page.getByRole("heading", { name: "无法读取分享列表", exact: true })).toBeVisible();
    await expect(page.getByText("请稍后重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "shares", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `shares error ${tag}`,
    );
  });

  test(`C history: loading ${tag}`, async ({ page }) => {
    test.setTimeout(120_000);
    await gotoPreview(page, viewport, "history-list", { extra: "&historyListDelayMs=8000" });
    await signIn(page);
    await mainNav(page).getByRole("button", { name: "播放历史", exact: true }).click();
    await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
    await expect(page.locator(".mp-empty-region").getByRole("status", { name: LOADING_COPY })).toBeVisible();
    await capture(
      page, "history", "loading", viewport,
      [".mp-page-title"], `history loading ${tag}`,
    );
  });

  test(`C search: request error ${tag}`, async ({ page }) => {
    test.setTimeout(90_000);
    const field = () => page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await gotoPreview(page, viewport, "m7a", { extra: "&searchFail=1" });
    await signIn(page);
    await field().fill("海边");
    await field().press("Enter");
    await expect(page.getByRole("heading", { name: "搜索失败", exact: true })).toBeVisible();
    await expect(page.getByText("搜索请求未完成，请重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "search", "request-error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `search request error ${tag}`,
    );
  });

  test(`C duplicates: loading and error ${tag}`, async ({ page }) => {
    test.setTimeout(120_000);
    const openDuplicates = async (extra: string) => {
      await gotoPreview(page, viewport, "duplicates", { extra });
      await signInWithRows(page);
      await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right" });
      await page.getByRole("menuitem", { name: "在此文件夹中查重", exact: true }).click();
      await expect(page.getByRole("heading", { name: "重复文件", exact: true })).toBeVisible();
      return page.getByRole("region", { name: "重复文件" });
    };

    const loadingView = await openDuplicates("&duplicatesDelayMs=8000");
    await expect(loadingView.getByRole("status", { name: "正在查找重复文件…" })).toBeVisible();
    await expect(loadingView.getByText(/^共 \d+ 组/)).toHaveCount(0);
    await capture(
      page, "duplicates", "loading", viewport,
      [".mp-page-title"], `duplicates loading ${tag}`,
    );

    const errorView = await openDuplicates("&duplicatesFail=1");
    await expect(errorView.getByRole("heading", { name: "查找重复文件失败", exact: true })).toBeVisible();
    await expect(errorView.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await expect(errorView.getByText(/^共 \d+ 组/)).toHaveCount(0);
    await capture(
      page, "duplicates", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `duplicates error ${tag}`,
    );
  });

  test(`C archive preview: empty, loading, error ${tag}`, async ({ page }) => {
    test.setTimeout(180_000);
    await gotoPreview(page, viewport, "m5b", { extra: "&archiveEmpty=1" });
    await signInWithRows(page);
    await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
    await expect(page.getByRole("list", { name: "压缩包条目列表" })).toBeVisible();
    await page.getByRole("button", { name: "打开 空文件夹", exact: true }).click();
    await expect(page.getByRole("heading", { name: "此目录为空", exact: true })).toBeVisible();
    await expect(page.getByText("当前压缩包目录下没有条目。", { exact: true })).toBeVisible();
    await expect(page.getByText(/^已加载 0 项/)).toHaveCount(0);
    await capture(
      page, "archive", "empty", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `archive empty ${tag}`,
    );

    await gotoPreview(page, viewport, "m5b", { extra: "&archiveDelayMs=8000" });
    await signInWithRows(page);
    await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
    await expect(page.getByRole("status", { name: "正在读取压缩包" })).toBeVisible();
    await capture(
      page, "archive", "loading", viewport,
      [".mp-page-title"], `archive loading ${tag}`,
    );

    await gotoPreview(page, viewport, "m5b", { extra: "&archiveFail=initial" });
    await signInWithRows(page);
    await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
    await expect(page.getByRole("heading", { name: "暂时无法读取压缩包", exact: true })).toBeVisible();
    await expect(page.getByText("读取目录内容失败，请重试。", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await capture(
      page, "archive", "error", viewport,
      [".mp-empty-title", ".mp-empty-desc", ".mp-page-title"], `archive error ${tag}`,
    );
  });

  for (const appearance of APPEARANCES) {
    test(`B appearance ${appearance}: settings, files, transfers, menu, dialog ${tag}`, async ({ page }) => {
      test.setTimeout(120_000);
      await gotoPreview(page, viewport, "showcase", {
        extra: appearance === "rt" ? "&rt=1" : "",
      });
      await signInWithRows(page);
      const beforeWallpaper = await page.locator(".mp-wallpaper-img").getAttribute("src");
      const { trigger, dialog } = await configureAppearance(page, appearance, beforeWallpaper);

      await expectNoHorizontalOverflow(page, `settings appearance ${appearance} ${tag}`);
      await expectMinTextContrast(
        page,
        [".mp-settings-category-heading", ".mp-setting-row-title"],
        `settings appearance ${appearance} ${tag}`,
      );
      await snap(page, "settings", `appearance-${appearance}`, viewport.width);
      await closeSettings(page, trigger, { checkFocusRing: true });
      await expect(dialog).toHaveCount(0);
      await page.mouse.move(0, 0);

      await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
      await expect(page.getByRole("option").first()).toBeVisible();
      await capture(
        page, "files", `appearance-${appearance}`, viewport,
        [".mp-page-title", '.mp-filter-chip[aria-pressed="true"]'],
        `files appearance ${appearance} ${tag}`,
      );

      await mainNav(page).getByRole("button", { name: /^传输/, exact: false }).click();
      await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
      await expect(page.locator(".mp-task-row").first()).toBeVisible();
      await capture(
        page, "transfers", `appearance-${appearance}`, viewport,
        [".mp-page-title", '.mp-filter-chip[aria-pressed="true"]', ".mp-task-name"],
        `transfers appearance ${appearance} ${tag}`,
      );

      await mainNav(page).getByRole("button", { name: "全部文件", exact: true }).click();
      await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
      const firstOption = page.getByRole("option").first();
      await expect(firstOption).toBeVisible();
      await firstOption.click({ button: "right" });
      const menu = page.getByRole("menu", { name: "条目操作" });
      await expect(menu).toBeVisible();
      await capture(
        page, "menu", `appearance-${appearance}`, viewport,
        [".mp-context-menu [role='menuitem']"],
        `menu appearance ${appearance} ${tag}`,
      );

      await menu.getByRole("menuitem", { name: "详细信息", exact: true }).click();
      const detail = page.getByRole("dialog", { name: "详细信息" });
      await expect(detail).toBeVisible();
      await expect(detail.locator(".mp-detail-name")).toBeVisible();
      await expect(detail.locator(".mp-detail-meta dt").first()).toBeVisible();
      await capture(
        page, "dialog", `appearance-${appearance}`, viewport,
        [".mp-detail-name", ".mp-detail-meta dt"],
        `dialog appearance ${appearance} ${tag}`,
      );
      await page.keyboard.press("Escape");
      await expect(detail).toHaveCount(0);
    });

    test(`B appearance ${appearance}: library wall ${tag}`, async ({ page }) => {
      test.setTimeout(120_000);
      await openCinemaWall(page, viewport, appearance);
      await capture(
        page, "library", `appearance-${appearance}`, viewport,
        [".mp-page-title", '.mp-segmented-item[aria-pressed="true"]', ".mp-work-poster-title"],
        `library appearance ${appearance} ${tag}`,
      );
    });
  }
}
