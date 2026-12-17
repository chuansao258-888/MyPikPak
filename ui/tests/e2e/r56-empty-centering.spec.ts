import { expect, test, type Page } from "@playwright/test";
import { LOADING_COPY } from "../../src/domain/format";

// UI-R56 item 12: a page-level state centres in the visible content area that is
// left under the page header and the chip rows, raised by the 4% optical offset.
const viewports = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
];

async function open(page: Page, viewport: { width: number; height: number }, scenario: string, delayMs: number, extra = "") {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=${delayMs}${extra}`);
}

async function settle(page: Page) {
  await page.mouse.move(0, 0);
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.evaluate(() => Promise.all(
    Array.from(document.querySelectorAll<HTMLImageElement>(".mp-empty-state img"), (image) => image.decode().catch(() => undefined)),
  ));
  await page.evaluate(async () => {
    // Continuous or paused animations do not have a reachable finished state.
    await Promise.all(document.getAnimations()
      .filter((animation) => animation.playState === "running" && Number.isFinite(animation.effect?.getComputedTiming().endTime))
      .map((animation) => animation.finished.catch(() => undefined)));
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
}

type Centering = {
  areaTop: number;
  areaBottom: number;
  regionTop: number;
  regionBottom: number;
  centerY: number;
  boxHeight: number;
};

async function measureCentering(page: Page): Promise<Centering> {
  return page.evaluate(() => {
    const state = document.querySelector(".mp-empty-region > .mp-empty-state, .mp-page-canvas > .mp-loading-state, .mp-files-loading-placeholder > .mp-loading-state");
    const region = state?.parentElement;
    if (!(state instanceof HTMLElement) || !(region instanceof HTMLElement)) {
      throw new Error("missing the shared centering container");
    }
    const scroll = document.querySelector('[data-testid="content-scroll"]');
    if (!(scroll instanceof HTMLElement)) throw new Error("missing the content scroll area");
    const above = Array.from(document.querySelectorAll(".mp-content-header, .mp-filter-chips"))
      .filter((element) => region.compareDocumentPosition(element) & Node.DOCUMENT_POSITION_PRECEDING)
      .map((element) => element.getBoundingClientRect().bottom);
    // The visible block (icon, title, description, action) rather than the element
    // rect, so a state that merely *looks* tall cannot pass.
    const parts = Array.from(state.children).map((child) => child.getBoundingClientRect());
    const top = Math.min(...parts.map((rect) => rect.top));
    const bottom = Math.max(...parts.map((rect) => rect.bottom));
    const box = state.getBoundingClientRect();
    const holder = region.getBoundingClientRect();
    return {
      areaTop: above.length ? Math.max(...above) : scroll.getBoundingClientRect().top,
      areaBottom: scroll.getBoundingClientRect().bottom,
      regionTop: holder.top,
      regionBottom: holder.bottom,
      centerY: (top + bottom) / 2,
      boxHeight: box.height,
    };
  });
}

async function expectCenteredInRemainingArea(page: Page, label: string) {
  const box = await measureCentering(page);
  const areaHeight = box.areaBottom - box.regionTop;
  expect(areaHeight, `${label}: 剩余可视高度`).toBeGreaterThan(240);
  // The shared container starts right after the header/chip rows and runs to the
  // bottom of the visible content area.
  const gap = box.regionTop - box.areaTop;
  expect(gap, `${label}: 状态块紧跟页头/筛选行`).toBeGreaterThanOrEqual(-1);
  expect(gap, `${label}: 页头与状态块的间距`).toBeLessThanOrEqual(24);
  expect(Math.abs(box.regionBottom - box.areaBottom), `${label}: 容器终点`).toBeLessThanOrEqual(2);
  const optical = box.regionTop + areaHeight / 2 - 0.04 * box.boxHeight;
  expect(
    Math.abs(box.centerY - optical),
    `${label}: 视觉中心 ${box.centerY.toFixed(1)} 相对期望 ${optical.toFixed(1)}`,
  ).toBeLessThanOrEqual(0.03 * areaHeight);
  // The optical offset raises the block, it never pushes it below the true centre.
  expect(box.centerY, `${label}: 视觉中心上移`).toBeLessThan(box.regionTop + areaHeight / 2);
}

for (const viewport of viewports) {
  const tag = `${viewport.width}x${viewport.height}`;

  test(`the files loading state centres in the visible area at ${tag}`, async ({ page }) => {
    // The synthetic drive read is held long enough that the loading state is still
    // on screen when the geometry is sampled.
    await open(page, viewport, "normal", 4_000);
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.locator(".mp-files-loading-placeholder").getByRole("status", { name: LOADING_COPY })).toBeVisible({ timeout: 20_000 });
    // UI-R63-2 (extended): no item count in the header while the folder is loading.
    await expect(page.locator(".mp-content-header")).not.toContainText("个项目");
    await settle(page);
    await expectCenteredInRemainingArea(page, `目录加载中 ${tag}`);
  });

  test(`an empty folder centres in the visible area at ${tag}`, async ({ page }) => {
    await open(page, viewport, "slow-travel-race", 0);
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("option", { name: /空归档夹/ })).toBeVisible();
    await page.getByRole("option", { name: /空归档夹/ }).dblclick();
    await expect(page.getByRole("heading", { name: "此文件夹为空" })).toBeVisible();
    await settle(page);
    await expectCenteredInRemainingArea(page, `空文件夹 ${tag}`);
  });

  test(`the search loading state centres in the visible area at ${tag}`, async ({ page }) => {
    // R63-3: the preview search query is held by the searchDelayMs knob, so the loading state
    // shared MO-03 copy is still on screen when the geometry is sampled.
    await open(page, viewport, "m7a", 0, "&searchDelayMs=12000");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await field.fill("海边");
    await field.press("Enter");
    await expect(page.locator(".mp-page-canvas").getByRole("status", { name: LOADING_COPY })).toBeVisible();
    await expect(page.locator(".mp-search-results .mp-content-header")).not.toContainText("个结果");
    await settle(page);
    await expectCenteredInRemainingArea(page, `搜索加载中 ${tag}`);
  });

  test(`a search with no hits centres in the visible area at ${tag}`, async ({ page }) => {
    await open(page, viewport, "m7a", 0);
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await field.fill("zzz-不存在");
    await field.press("Enter");
    await expect(page.getByRole("heading", { name: "没有匹配结果" })).toBeVisible();
    await settle(page);
    await expectCenteredInRemainingArea(page, `搜索无结果 ${tag}`);
  });

  test(`the trash empty state centres in the visible area at ${tag}`, async ({ page }) => {
    await open(page, viewport, "m4-scope-change", 0);
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("option").first()).toBeVisible();
    await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
    await page.getByRole("button", { name: "清空回收站", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "清空回收站" });
    const submit = dialog.getByRole("button", { name: "清空回收站", exact: true });
    await submit.click();
    await expect(dialog).toContainText("全部 8 项（包括尚未显示的项目），此操作无法撤销。");
    await submit.click();
    await expect(page.getByRole("heading", { name: "回收站为空" })).toBeVisible();
    await settle(page);
    await expectCenteredInRemainingArea(page, `回收站空态 ${tag}`);
  });
}
