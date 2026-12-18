import { expect, test, type Locator, type Page } from "@playwright/test";
import { open } from "./fe01-geometry-helpers";
import { openLibraryImport, showCollectionTreeIfNeeded } from "./helpers/library";

// CONS-R16 (user 2026-12-15 「好」): control height and type size come from the
// shared components, so the same control keeps one size on every page at 1440
// and 980 px. Guard: ui/tests/unit/guards/cons-r16-control-geometry.test.ts.

const TOLERANCE = 0.5;

interface Sample {
  page: string;
  selector: string;
  index: number;
  width: number;
  height: number;
  fontSize: number;
}

async function sampleAll(pageName: string, selector: string, locator: Locator): Promise<Sample[]> {
  const total = await locator.count();
  const samples: Sample[] = [];
  for (let index = 0; index < total; index += 1) {
    const target = locator.nth(index);
    if (!(await target.isVisible())) continue;
    const metrics = await target.evaluate((node) => ({
      width: node.getBoundingClientRect().width,
      height: node.getBoundingClientRect().height,
      fontSize: Number.parseFloat(window.getComputedStyle(node).fontSize),
    }));
    samples.push({ page: pageName, selector, index, ...metrics });
  }
  expect(samples.length, `${pageName} ${selector} has at least one visible sample`).toBeGreaterThan(0);
  return samples;
}

async function pushSamples(
  target: Sample[],
  pageName: string,
  selector: string,
  locator: Locator,
): Promise<void> {
  target.push(...await sampleAll(pageName, selector, locator));
}

function expectSame(samples: readonly Sample[], height: number, fontSize: number): void {
  expect(samples.length, "at least one sample").toBeGreaterThan(0);
  for (const item of samples) {
    const context = `${item.page} ${item.selector} [${item.index}]`;
    expect(Math.abs(item.height - height), `${context} height ${item.height} vs ${height}`).toBeLessThanOrEqual(TOLERANCE);
    expect(Math.abs(item.fontSize - fontSize), `${context} font-size ${item.fontSize} vs ${fontSize}`).toBeLessThanOrEqual(TOLERANCE);
  }
}

function expectSquare(samples: readonly Sample[], size: number, label: string): void {
  expect(samples.length, `at least one ${label} sample`).toBeGreaterThan(0);
  for (const item of samples) {
    const context = `${item.page} ${item.selector} [${item.index}]`;
    expect(Math.abs(item.width - size), `${context} ${label} width ${item.width}`).toBeLessThanOrEqual(TOLERANCE);
    expect(Math.abs(item.height - size), `${context} ${label} height ${item.height}`).toBeLessThanOrEqual(TOLERANCE);
  }
}

function expectIcons(samples: readonly Sample[], size = 28): void {
  expectSquare(samples, size, "icon");
}

async function signIn(page: Page, heading = "全部文件"): Promise<void> {
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: heading, exact: true })).toBeVisible({ timeout: 15_000 });
  await expect(page.locator(".mp-login-toast")).toHaveCount(0);
}

// A lazy page chunk paints PageShell (the page title and no controls) until it resolves —
// see first-paint.spec.ts. Its heading matches the page title, so title visibility alone
// does not prove the real page mounted.
async function pageSettled(page: Page): Promise<void> {
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  await expect(page.locator(".mp-content-title-row:visible button:visible").first()).toBeVisible();
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
}

async function measureFiles(
  page: Page,
  width: number,
  chips: Sample[],
  triggers: Sample[],
  icons: Sample[],
  actions: Sample[],
  toolbarMore: Sample[],
): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m7a");
  await signIn(page);
  await pushSamples(chips, "files", ".mp-filter-chip", page.locator(".mp-files-root .mp-filter-chip"));
  if (width > 1120) {
    await pushSamples(triggers, "files", ".mp-sort-trigger", page.locator(".mp-sort-trigger"));
  }
  await pushSamples(icons, "files", 'button[aria-label="刷新"]', page.getByRole("button", { name: "刷新", exact: true }));
  await pushSamples(actions, "files", ".mp-toolbar-action", page.locator(".mp-toolbar-action"));
  if (width <= 1120) {
    await pushSamples(toolbarMore, "files", ".mp-toolbar-more", page.locator(".mp-toolbar-more"));
  }

  const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await field.fill("海边");
  await field.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible({ timeout: 10_000 });
  await pushSamples(chips, "search", ".mp-filter-chip", page.locator(".mp-search-results .mp-filter-chip"));
  if (width > 1120) {
    await pushSamples(triggers, "search", ".mp-sort-trigger", page.locator(".mp-sort-trigger"));
  }
}

async function measureTransfers(page: Page, width: number, chips: Sample[], segments: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m5a-uploads");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible({ timeout: 10_000 });
  await pageSettled(page);
  await pushSamples(chips, "transfers", ".mp-filter-chip", page.locator(".mp-transfers-page .mp-filter-chip"));
  await pushSamples(segments, "transfers", ".mp-segmented-item", page.locator(".mp-transfers-page .mp-transfer-scope .mp-segmented-item"));
}

async function measureTrash(page: Page, width: number, icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m4-writes");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
  await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible({ timeout: 10_000 });
  await pageSettled(page);
  await pushSamples(icons, "trash", 'button[aria-label="刷新"]', page.getByRole("button", { name: "刷新", exact: true }));
}

async function measureShares(page: Page, width: number, chips: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "share-lifecycle");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.getByRole("heading", { name: "我的分享", exact: true })).toBeVisible({ timeout: 10_000 });
  await pushSamples(chips, "shares", ".mp-filter-chip", page.locator(".mp-shares-page .mp-filter-chip"));
  await pushSamples(icons, "shares", 'button[aria-label="刷新"]', page.getByRole("button", { name: "刷新", exact: true }));
}

async function measureDuplicates(page: Page, width: number, chips: Sample[], triggers: Sample[], segments: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "duplicates");
  await signIn(page);
  await page.getByRole("option", { name: /旅行照片/ }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
  await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 10_000 });
  await pushSamples(chips, "duplicates", ".mp-filter-chip", page.locator(".mp-duplicates-page .mp-filter-chip"));
  await pushSamples(triggers, "duplicates", ".mp-select-trigger", page.locator(".mp-duplicates-select-field .mp-select-trigger"));
  await pushSamples(segments, "duplicates", ".mp-segmented-item", page.locator(".mp-duplicates-controls .mp-segmented-item"));
  await pushSamples(icons, "duplicates", 'button[aria-label="重新扫描"]', page.locator('.mp-duplicates-header-actions button[aria-label="重新扫描"]'));
}

async function setupLibrary(page: Page, width: number): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "library");
  await signIn(page);
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible({ timeout: 15_000 });
  await pageSettled(page);
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible({ timeout: 15_000 });
}

async function measureLibrary(
  page: Page,
  width: number,
  chips: Sample[],
  triggers: Sample[],
  segments: Sample[],
  icons: Sample[],
): Promise<void> {
  await setupLibrary(page, width);

  await pushSamples(segments, "library", ".mp-segmented-item", page.locator(".mp-library-sticky .mp-segmented-item"));
  await pushSamples(chips, "library", ".mp-filter-chip", page.locator(".mp-library-state-chips .mp-filter-chip"));
  if (width > 1120) {
    await pushSamples(triggers, "library works", ".mp-sort-trigger", page.locator(".mp-library-facets .mp-sort-trigger"));
  }
  await pushSamples(triggers, "library pickers", ".mp-menu-trigger", page.locator(".mp-library-entity-pickers .mp-menu-trigger"));

  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "演员", exact: true }).click();
  await pushSamples(segments, "library actors", ".mp-segmented-item", page.locator(".mp-library-sticky .mp-segmented-item"));
  if (width > 1120) {
    await pushSamples(triggers, "library actors", ".mp-sort-trigger", page.locator(".mp-library-entity-tools .mp-sort-trigger"));
  }

  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
  await pushSamples(segments, "collections overview", ".mp-segmented-item", page.locator(".mp-library-sticky .mp-segmented-item"));
  await showCollectionTreeIfNeeded(page, width);
  const row = page.locator(".mp-collection-tree-row").first();
  await expect(row).toBeVisible({ timeout: 10_000 });
  await row.hover();
  await pushSamples(icons, "collections tree", ".mp-collection-tree-row .mp-icon-button", page.locator(".mp-collection-tree-row .mp-icon-button"));
}

async function measureCloud(page: Page, width: number, chips: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, width === 980 ? 720 : 900, "m5b");
  await signIn(page);
  await page.getByRole("button", { name: /^云下载，\d+ 个活动任务$/ }).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await panel.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible({ timeout: 10_000 });
  await pushSamples(chips, "cloud", ".mp-filter-chip", page.locator(".mp-cloud-page .mp-filter-chip"));
  await pushSamples(icons, "cloud", 'button[aria-label="刷新"]', page.getByRole("button", { name: "刷新", exact: true }));
}

async function assertMatrix(page: Page, width: number): Promise<{
  chips: Sample[]; triggers: Sample[]; segments: Sample[]; icons: Sample[]; actions: Sample[]; toolbarMore: Sample[];
}> {
  const chips: Sample[] = [];
  const triggers: Sample[] = [];
  const segments: Sample[] = [];
  const icons: Sample[] = [];
  const actions: Sample[] = [];
  const toolbarMore: Sample[] = [];

  await measureFiles(page, width, chips, triggers, icons, actions, toolbarMore);
  await measureTransfers(page, width, chips, segments);
  await measureTrash(page, width, icons);
  await measureShares(page, width, chips, icons);
  await measureDuplicates(page, width, chips, triggers, segments, icons);
  await measureLibrary(page, width, chips, triggers, segments, icons);
  await measureCloud(page, width, chips, icons);

  // CONS-R16 standard: chips 30/13, dropdowns/sort/segments 36/13, refresh icons 28,
  // toolbar actions 36/14, compact more button 40×40.
  expectSame(chips, 30, 13);
  expectSame(triggers, 36, 13);
  expectSame(segments, 36, 13);
  expectSame(actions, 36, 14);
  expectIcons(icons);
  if (width <= 1120) expectSquare(toolbarMore, 40, "toolbar more");
  return { chips, triggers, segments, icons, actions, toolbarMore };
}

for (const width of [1440, 980]) {
  test(`cons-r16 control size matrix at ${width}px`, async ({ page }) => {
    test.setTimeout(240_000);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await assertMatrix(page, width);
  });
}

test("cons_r16_matrix_checks_all_matches_and_icon_widths", async ({ page }) => {
  test.setTimeout(240_000);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await setupLibrary(page, 1440);

  const chips = await sampleAll("library", ".mp-filter-chip", page.locator(".mp-library-state-chips .mp-filter-chip"));
  expectSame(chips, 30, 13);
  const segments = await sampleAll("library", ".mp-segmented-item", page.locator(".mp-segmented-item"));
  expectSame(segments, 36, 13);

  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
  const row = page.locator(".mp-collection-tree-row").first();
  await expect(row).toBeVisible({ timeout: 10_000 });
  await row.hover();
  await page.getByRole("button", { name: "预览片单 操作" }).click();
  await page.getByRole("menuitem", { name: "新建子合集" }).click();
  const input = page.getByRole("textbox", { name: "合集名称" });
  await input.fill("子片单");
  await input.press("Enter");
  await expect(page.getByRole("treeitem", { name: "子片单" })).toBeVisible();
  await row.hover();
  const collectionIcons = await sampleAll(
    "collections tree",
    ".mp-collection-tree-row .mp-icon-button",
    page.locator(".mp-collection-tree-row .mp-icon-button"),
  );
  expect(collectionIcons.length).toBeGreaterThanOrEqual(2);
  expectIcons(collectionIcons, 28);
  const allSmallIcons = await sampleAll("library", ".mp-icon-button--sm", page.locator(".mp-icon-button--sm"));
  expectIcons(allSmallIcons, 28);
});
