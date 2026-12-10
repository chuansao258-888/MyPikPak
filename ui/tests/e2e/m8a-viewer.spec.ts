import { expect, test } from "@playwright/test";

function srgbToLuminance(r: number, g: number, b: number): number {
  const linear = [r, g, b].map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * linear[0]! + 0.7152 * linear[1]! + 0.0722 * linear[2]!;
}

function parseRgb(color: string): [number, number, number] {
  const m = color.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)/);
  if (!m) throw new Error(`Cannot parse color: ${color}`);
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

function contrastRatio(fg: string, bg: string): number {
  const l1 = srgbToLuminance(...parseRgb(fg));
  const l2 = srgbToLuminance(...parseRgb(bg));
  const bright = Math.max(l1, l2);
  const dark = Math.min(l1, l2);
  return (bright + 0.05) / (dark + 0.05);
}

test("15 landscape viewer geometry, full filmstrip, contrast >= 4.5:1, wheel zoom, and thumbnail select", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=viewer-image-ok&chrome=hidden&delayMs=0");

  await expect(page.getByText("4032 × 3024")).toBeVisible();
  await expect(page.getByText("3 / 16")).toBeVisible();

  // MU-01: full 112px filmstrip inside viewport, zero scrollbars
  const filmBox = await page.getByRole("region", { name: "缩略图胶片" }).boundingBox();
  expect(Math.round(filmBox!.width)).toBe(1320);
  expect(Math.round(filmBox!.height)).toBe(112);
  expect(filmBox!.y + filmBox!.height).toBeLessThanOrEqual(860);

  const hasScrollbars = await page.evaluate(() => {
    const d = document.documentElement;
    return d.scrollHeight > d.clientHeight || d.scrollWidth > d.clientWidth;
  });
  expect(hasScrollbars).toBe(false);

  // MU-02: dark glass chrome with light text contrast >= 4.5:1 against #141820 stage
  const resColor = await page.locator(".mp-viewer-resolution").evaluate((el) => getComputedStyle(el).color);
  const titleColor = await page.locator(".mp-viewer-title").evaluate((el) => getComputedStyle(el).color);
  expect(contrastRatio(resColor, "rgb(20, 24, 32)")).toBeGreaterThanOrEqual(4.5);
  expect(contrastRatio(titleColor, "rgb(20, 24, 32)")).toBeGreaterThanOrEqual(4.5);

  // MU-04: fitted 4032x3024 image displays real fit percentage (< 100%), not "100%"
  const initialZoomText = await page.locator(".mp-viewer-zoom-label").innerText();
  expect(initialZoomText).not.toBe("100%");

  // MU-05: wheel zooms without Ctrl
  await page.locator(".mp-viewer-stage").hover();
  await page.mouse.wheel(0, -120);
  const afterWheelText = await page.locator(".mp-viewer-zoom-label").innerText();
  expect(afterWheelText).not.toBe(initialZoomText);

  await page.screenshot({ path: "dist/screenshots/viewer-image-ok.png" });

  // MU-03: clicking a filmstrip thumbnail selects it
  await page.getByRole("listitem", { name: "风景照片_5.jpg" }).click();
  await expect(page.getByText("5 / 16")).toBeVisible();

  // MU-11: arrow keys ignored while more menu is open; Escape closes menu first
  await page.getByRole("button", { name: "更多操作" }).click();
  await expect(page.getByRole("menu", { name: "更多操作菜单" })).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByText("5 / 16")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu", { name: "更多操作菜单" })).toHaveCount(0);
});

async function assertChromeInsideViewport(page: import("@playwright/test").Page, width: number, height: number) {
  const selectors = [
    page.getByRole("button", { name: "关闭窗口" }),
    page.getByRole("button", { name: "缩小" }),
    page.getByRole("button", { name: "放大" }),
    page.locator(".mp-viewer-resolution"),
  ];
  // UI-R72 (44b7a635): filmstrip group arrows were intentionally restored.
  await expect(page.getByRole("button", { name: "上一组" })).toHaveCount(1);
  await expect(page.getByRole("button", { name: "下一组" })).toHaveCount(1);
  await expect(page.getByRole("button", { name: "上一项" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "下一项" })).toHaveCount(0);
  for (const loc of selectors) {
    const box = await loc.boundingBox();
    expect(box).not.toBeNull();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.y).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(width + 0.5);
    expect(box!.y + box!.height).toBeLessThanOrEqual(height + 0.5);
  }
  const topbarBox = await page.locator(".mp-viewer-topbar").boundingBox();
  const stageBox = await page.locator(".mp-viewer-stage").boundingBox();
  const toolbarBox = await page.getByRole("toolbar", { name: "图片工具" }).boundingBox();
  const filmBox = await page.getByRole("region", { name: "缩略图胶片" }).boundingBox();
  expect(topbarBox).not.toBeNull();
  expect(stageBox).not.toBeNull();
  expect(toolbarBox).not.toBeNull();
  expect(filmBox).not.toBeNull();
  expect(stageBox!.y).toBeGreaterThanOrEqual(topbarBox!.y + topbarBox!.height - 0.5);
  expect(stageBox!.y + stageBox!.height).toBeLessThanOrEqual(filmBox!.y + 0.5);
  expect(toolbarBox!.y).toBeGreaterThanOrEqual(filmBox!.y - 0.5);
  expect(toolbarBox!.y + toolbarBox!.height).toBeLessThanOrEqual(filmBox!.y + filmBox!.height + 0.5);
  const trackBox = await page.locator(".mp-viewer-filmstrip-items").boundingBox();
  expect(trackBox).not.toBeNull();
  expect(trackBox!.x).toBeGreaterThanOrEqual(0);
  expect(trackBox!.x + trackBox!.width).toBeLessThanOrEqual(width + 0.5);
  expect(trackBox!.y + trackBox!.height).toBeLessThanOrEqual(height + 0.5);
  const activeThumbBox = await page.locator('[data-film-current="true"]').boundingBox();
  expect(activeThumbBox).not.toBeNull();
  expect(activeThumbBox!.x).toBeGreaterThanOrEqual(trackBox!.x - 1);
  expect(activeThumbBox!.x + activeThumbBox!.width).toBeLessThanOrEqual(trackBox!.x + trackBox!.width + 1);
}

test("viewer-image-ok at 980x700 and 720x600 keeps all chrome and thumbnails inside viewport (MU-20)", async ({ page }) => {
  for (const [w, h] of [[980, 700], [720, 600], [1320, 860]] as const) {
    await page.setViewportSize({ width: w, height: h });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=viewer-image-ok&chrome=hidden&delayMs=0");
    await expect(page.getByText("3 / 16")).toBeVisible();
    await assertChromeInsideViewport(page, w, h);
    if (w === 980 && h === 700) {
      await page.screenshot({ path: "dist/screenshots/viewer-980x700.png" });
    }
  }
});

test("41 portrait viewer geometry at 544x1022", async ({ page }) => {
  await page.setViewportSize({ width: 544, height: 1022 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=viewer-portrait&chrome=hidden&delayMs=0");

  await expect(page.getByText("3024 × 4032")).toBeVisible();
  await expect(page.getByText("1 / 6")).toBeVisible();
  const filmBox = await page.getByRole("region", { name: "缩略图胶片" }).boundingBox();
  const thumbBox = await page.locator(".mp-viewer-thumb-btn").first().boundingBox();
  expect(Math.round(filmBox!.width)).toBe(544);
  expect(Math.round(filmBox!.height)).toBeLessThanOrEqual(120);
  expect(filmBox!.y + filmBox!.height).toBeLessThanOrEqual(1022);
  expect(Math.round(thumbBox!.width)).toBe(96);
  expect(Math.round(thumbBox!.height)).toBe(61);
  await page.screenshot({ path: "dist/screenshots/viewer-portrait.png" });
});

test("199 load failure recovers to 200 and 201 boundary does not wrap", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });

  await page.goto("/?scenario=viewer-load-fail&chrome=hidden&delayMs=0");
  await expect(page.getByText("预览读取失败")).toBeVisible();
  await expect(page.getByText("1 / 16")).toBeVisible();
  // MU-25: failed state shows — and disables zoom/fit/rotate
  await expect(page.getByRole("button", { name: "—" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "适应窗口" })).toBeDisabled();
  await expect(page.getByRole("button", { name: "向右旋转" })).toBeDisabled();
  await page.screenshot({ path: "dist/screenshots/viewer-load-fail.png" });
  await page.getByRole("button", { name: "重新读取图片" }).click();
  await expect(page.getByText("已恢复预览")).toBeVisible();

  await page.goto("/?scenario=viewer-boundary&chrome=hidden&delayMs=0");
  await expect(page.getByText("16 / 16")).toBeVisible();
  // MU-21: all thumbnails in the last windowed range (items 6..15) render <img> (not stuck as placeholders)
  await expect(page.locator(".mp-viewer-thumb-img")).toHaveCount(10);
  await page.keyboard.press("ArrowRight");
  await expect(page.getByText("已是最后一项")).toBeVisible();
  // MU-24: overlay card contrast >= 4.5:1 against its opaque >= 86% dark surface
  const overlayBg = await page.locator(".mp-viewer-overlay-card").evaluate((el) => getComputedStyle(el).backgroundColor);
  const overlayTitleFg = await page.locator(".mp-viewer-overlay-title").evaluate((el) => getComputedStyle(el).color);
  expect(contrastRatio(overlayTitleFg, overlayBg)).toBeGreaterThanOrEqual(4.5);
  const filmBox = await page.getByRole("region", { name: "缩略图胶片" }).boundingBox();
  expect(filmBox!.y + filmBox!.height).toBeLessThanOrEqual(860);
  await page.screenshot({ path: "dist/screenshots/viewer-boundary.png" });
});

test("UI-R56.8 & UI-R56.10: frameless top bar, borderless image stage, floating toolbar, keyboard zoom, and text reader", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=viewer-image-ok&chrome=hidden&delayMs=0");

  await expect(page.getByRole("button", { name: "最小化窗口" })).toBeVisible();
  await expect(page.getByRole("button", { name: "最大化或还原窗口" })).toBeVisible();
  await expect(page.getByRole("button", { name: "关闭窗口" })).toBeVisible();

  const stageBorders = await page.locator(".mp-viewer-stage").evaluate((el) => {
    const s = getComputedStyle(el);
    return [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth];
  });
  expect(stageBorders).toEqual(["0px", "0px", "0px", "0px"]);

  const toolbar = page.getByRole("toolbar", { name: "图片工具" });
  await expect(toolbar).toBeVisible();
  for (const label of ["缩小", "放大", "适应窗口", "向右旋转", "下载"]) {
    await expect(toolbar.getByRole("button", { name: label })).toBeVisible();
  }
  await expect(toolbar.getByRole("button", { name: "上一项" })).toHaveCount(0);
  await expect(toolbar.getByRole("button", { name: "下一项" })).toHaveCount(0);

  const zoomLabel = toolbar.locator(".mp-viewer-zoom-label");
  const fitText = await zoomLabel.innerText();
  await page.keyboard.press("=");
  expect(await zoomLabel.innerText()).not.toBe(fitText);
  await page.keyboard.press("0");
  expect(await zoomLabel.innerText()).toBe(fitText);

  await page.goto("/?scenario=viewer-text-truncated&chrome=hidden&delayMs=0");
  await expect(page.getByRole("button", { name: "最小化窗口" })).toBeVisible();
  await expect(page.getByRole("button", { name: "最大化或还原窗口" })).toBeVisible();
  await expect(page.getByRole("button", { name: "关闭窗口" })).toBeVisible();
  await expect(page.getByText(/2026-11-27 INFO server started/)).toBeVisible();
  await expect(page.getByText("仅显示前 2 MB")).toBeVisible();

  const wrapBtn = page.getByRole("button", { name: "自动换行" });
  await expect(wrapBtn).toHaveAttribute("aria-pressed", "true");
  await wrapBtn.click();
  await expect(wrapBtn).toHaveAttribute("aria-pressed", "false");
});
