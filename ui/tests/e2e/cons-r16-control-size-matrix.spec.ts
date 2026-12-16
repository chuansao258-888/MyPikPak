import { expect, test, type Locator, type Page } from "@playwright/test";
import { open } from "./fe01-geometry-helpers";
import { openLibraryImport } from "./helpers/library";

// CONS-R16 (user 2026-12-15 「好」): control height and type size come from the
// shared components, so the same control keeps one size on every page at 1440
// and 980 px. Guard: ui/tests/unit/guards/cons-r16-control-geometry.test.ts.

const TOLERANCE = 0.5;

interface Sample {
  page: string;
  height: number;
  fontSize: number;
}

async function sample(pageName: string, locator: Locator): Promise<Sample> {
  const target = locator.first();
  await expect(target).toBeVisible();
  const metrics = await target.evaluate((node) => ({
    height: node.getBoundingClientRect().height,
    fontSize: Number.parseFloat(window.getComputedStyle(node).fontSize),
  }));
  return { page: pageName, ...metrics };
}

function expectSame(samples: readonly Sample[], height: number, fontSize: number): void {
  expect(samples.length, "at least one sample").toBeGreaterThan(0);
  for (const item of samples) {
    expect(Math.abs(item.height - height), `${item.page} height ${item.height} vs ${height}`).toBeLessThanOrEqual(TOLERANCE);
    expect(Math.abs(item.fontSize - fontSize), `${item.page} font-size ${item.fontSize} vs ${fontSize}`).toBeLessThanOrEqual(TOLERANCE);
  }
}

async function signIn(page: Page, heading = "全部文件"): Promise<void> {
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: heading, exact: true })).toBeVisible({ timeout: 15_000 });
  await expect(page.locator(".mp-login-toast")).toHaveCount(0);
}

async function measureFiles(page: Page, width: number, chips: Sample[], triggers: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m7a");
  await signIn(page);
  chips.push(await sample("files", page.locator(".mp-files-root .mp-filter-chip")));
  if (width > 1120) triggers.push(await sample("files", page.locator(".mp-sort-trigger:visible")));
  icons.push(await sample("files", page.getByRole("button", { name: "刷新", exact: true })));

  const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await field.fill("海边");
  await field.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible({ timeout: 10_000 });
  chips.push(await sample("search", page.locator(".mp-search-results .mp-filter-chip")));
  if (width > 1120) triggers.push(await sample("search", page.locator(".mp-sort-trigger:visible")));
}

async function measureTransfers(page: Page, width: number, chips: Sample[], segments: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m5a-uploads");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible({ timeout: 10_000 });
  chips.push(await sample("transfers", page.locator(".mp-transfers-page .mp-filter-chip")));
  segments.push(await sample("transfers", page.locator(".mp-transfers-page .mp-transfer-scope .mp-segmented-item")));
}

async function measureTrash(page: Page, width: number, icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m4-writes");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
  await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible({ timeout: 10_000 });
  icons.push(await sample("trash", page.getByRole("button", { name: "刷新", exact: true })));
}

async function measureShares(page: Page, width: number, chips: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "share-lifecycle");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.getByRole("heading", { name: "我的分享", exact: true })).toBeVisible({ timeout: 10_000 });
  chips.push(await sample("shares", page.locator(".mp-shares-page .mp-filter-chip")));
  icons.push(await sample("shares", page.getByRole("button", { name: "刷新", exact: true })));
}

async function measureDuplicates(page: Page, width: number, chips: Sample[], triggers: Sample[], segments: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "duplicates");
  await signIn(page);
  await page.getByRole("option", { name: /旅行照片/ }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
  await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 10_000 });
  chips.push(await sample("duplicates", page.locator(".mp-duplicates-page .mp-filter-chip")));
  triggers.push(await sample("duplicates", page.locator(".mp-duplicates-select-field .mp-select-trigger")));
  segments.push(await sample("duplicates", page.locator(".mp-duplicates-controls .mp-segmented-item")));
  icons.push(await sample("duplicates", page.locator('.mp-duplicates-header-actions button[aria-label="重新扫描"]')));
}

async function measureLibrary(page: Page, width: number, chips: Sample[], triggers: Sample[], segments: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "library");
  await signIn(page);
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible({ timeout: 15_000 });
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible({ timeout: 15_000 });

  segments.push(await sample("library", page.locator(".mp-library-sticky .mp-segmented-item")));
  chips.push(await sample("library", page.locator(".mp-library-state-chips .mp-filter-chip")));
  if (width > 1120) triggers.push(await sample("library works", page.locator(".mp-library-facets .mp-sort-trigger")));
  triggers.push(await sample("library pickers", page.locator(".mp-library-entity-pickers .mp-menu-trigger")));

  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "演员", exact: true }).click();
  segments.push(await sample("library actors", page.locator(".mp-library-sticky .mp-segmented-item")));
  if (width > 1120) triggers.push(await sample("library actors", page.locator(".mp-library-entity-tools .mp-sort-trigger")));

  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
  segments.push(await sample("collections overview", page.locator(".mp-library-sticky .mp-segmented-item")));
}

async function measureCloud(page: Page, width: number, chips: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m5b");
  await signIn(page);
  await page.getByRole("button", { name: /^云下载，\d+ 个活动任务$/ }).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await panel.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible({ timeout: 10_000 });
  chips.push(await sample("cloud", page.locator(".mp-cloud-page .mp-filter-chip")));
  icons.push(await sample("cloud", page.getByRole("button", { name: "刷新", exact: true })));
}

for (const width of [1440, 980]) {
  test(`cons-r16 control size matrix at ${width}px`, async ({ page }) => {
    test.setTimeout(240_000);
    await page.emulateMedia({ reducedMotion: "reduce" });
    const chips: Sample[] = [];
    const triggers: Sample[] = [];
    const segments: Sample[] = [];
    const icons: Sample[] = [];

    await measureFiles(page, width, chips, triggers, icons);
    await measureTransfers(page, width, chips, segments);
    await measureTrash(page, width, icons);
    await measureShares(page, width, chips, icons);
    await measureDuplicates(page, width, chips, triggers, segments, icons);
    await measureLibrary(page, width, chips, triggers, segments);
    await measureCloud(page, width, chips, icons);

    // CONS-R16 standard: chips 30/13, dropdowns/sort/segments 36/13, refresh icons 28.
    expectSame(chips, 30, 13);
    expectSame(triggers, 36, 13);
    expectSame(segments, 36, 13);
    for (const icon of icons) {
      expect(Math.abs(icon.height - 28), `${icon.page} icon height ${icon.height}`).toBeLessThanOrEqual(TOLERANCE);
    }
  });
}
