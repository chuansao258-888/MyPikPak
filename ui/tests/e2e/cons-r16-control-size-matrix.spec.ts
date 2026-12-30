import { expect, test, type Locator, type Page } from "@playwright/test";
import { open } from "./fe01-geometry-helpers";
import { bareRulesOnComponents } from "./helpers/component-surface";
import { confirmScrapeOptions, openLibraryImport, openScrapePage, showCollectionTreeIfNeeded } from "./helpers/library";
import { expectSingleOpenBar } from "./helpers/selectionBar";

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

function viewportHeight(width: number): number {
  return width === 980 ? 720 : width === 1680 ? 960 : 900;
}

// GATE-D4 / FB-18 (2026-12-19): every labelled control in a page header row shares the
// 36 px tier, and no header control is clipped past the row/header right edge.
// Every page of the matrix passes here, so the page-wide CONS-R16 check runs here too.
async function assertHeaderRow(page: Page, label: string): Promise<void> {
  expect(await bareRulesOnComponents(page), `${label}: page rules on bare elements leave components alone`).toEqual([]);
  const metrics = await page.evaluate(() => {
    const visible = (el: Element) => {
      const rect = el.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0 && getComputedStyle(el).visibility !== "hidden";
    };
    const rows = [...document.querySelectorAll<HTMLElement>(".mp-content-title-row")].filter(visible);
    const row = rows.at(-1);
    if (!row) return { missing: true };
    const rowRect = row.getBoundingClientRect();
    const controls = [...row.querySelectorAll<HTMLElement>("button, [role='combobox']")].filter(visible);
    const labelled = controls.filter((el) =>
      (el.textContent ?? "").trim().length > 0 && !el.classList.contains("mp-filter-chip"));
    const headers = [...document.querySelectorAll<HTMLElement>(".mp-content-header")].filter(visible);
    const header = headers.at(-1);
    const headerRect = header?.getBoundingClientRect();
    const headerControls = header
      ? [...header.querySelectorAll<HTMLElement>("button, [role='combobox']")].filter(visible)
      : [];
    return {
      missing: false,
      rowRight: rowRect.right,
      rowLeft: rowRect.left,
      labelled: labelled.map((el) => ({
        text: (el.textContent ?? "").trim().slice(0, 24),
        height: el.getBoundingClientRect().height,
      })),
      maxControlRight: controls.length ? Math.max(...controls.map((el) => el.getBoundingClientRect().right)) : rowRect.right,
      minControlLeft: controls.length ? Math.min(...controls.map((el) => el.getBoundingClientRect().left)) : rowRect.left,
      headerRight: headerRect?.right ?? null,
      headerLeft: headerRect?.left ?? null,
      maxHeaderControlRight: headerControls.length
        ? Math.max(...headerControls.map((el) => el.getBoundingClientRect().right))
        : null,
      minHeaderControlLeft: headerControls.length
        ? Math.min(...headerControls.map((el) => el.getBoundingClientRect().left))
        : null,
    };
  });
  expect(metrics.missing, `${label} has a page header row`).toBe(false);
  if (metrics.missing) return;
  for (const item of metrics.labelled ?? []) {
    expect(Math.abs(item.height - 36), `${label} labelled header control "${item.text}" height ${item.height}`).toBeLessThanOrEqual(TOLERANCE);
  }
  expect(metrics.maxControlRight, `${label} title-row control right edge`).toBeLessThanOrEqual((metrics.rowRight ?? 0) + 1);
  expect(metrics.minControlLeft, `${label} title-row control left edge`).toBeGreaterThanOrEqual((metrics.rowLeft ?? 0) - 1);
  if (metrics.headerRight !== null && metrics.headerRight !== undefined) {
    expect(metrics.maxHeaderControlRight ?? 0, `${label} header control right edge`).toBeLessThanOrEqual(metrics.headerRight + 1);
    expect(metrics.minHeaderControlLeft ?? Number.POSITIVE_INFINITY, `${label} header control left edge`)
      .toBeGreaterThanOrEqual((metrics.headerLeft ?? 0) - 1);
  }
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
  await open(page, width, viewportHeight(width), "m7a");
  await signIn(page);
  await assertHeaderRow(page, `files@${width}`);
  await pushSamples(chips, "files", ".mp-filter-chip", page.locator(".mp-files-root .mp-filter-chip"));
  if (width > 1120) {
    await pushSamples(triggers, "files", ".mp-sort-trigger", page.locator(".mp-sort-trigger"));
  }
  await pushSamples(icons, "files", 'button[aria-label="刷新"]', page.getByRole("button", { name: "刷新", exact: true }));
  await pushSamples(actions, "files", ".mp-toolbar-action", page.locator(".mp-toolbar-action"));
  if (width <= 1120 && await page.locator(".mp-toolbar-more").count() > 0) {
    await pushSamples(toolbarMore, "files", ".mp-toolbar-more", page.locator(".mp-toolbar-more"));
  }

  const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await field.fill("海边");
  await field.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible({ timeout: 10_000 });
  await assertHeaderRow(page, `search@${width}`);
  await pushSamples(chips, "search", ".mp-filter-chip", page.locator(".mp-search-results .mp-filter-chip"));
  if (width > 1120) {
    await pushSamples(triggers, "search", ".mp-sort-trigger", page.locator(".mp-sort-trigger"));
  }
}

async function measureTransfers(page: Page, width: number, chips: Sample[], segments: Sample[]): Promise<void> {
  await open(page, width, viewportHeight(width), "m5a-uploads");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible({ timeout: 10_000 });
  await pageSettled(page);
  await assertHeaderRow(page, `transfers@${width}`);
  await pushSamples(chips, "transfers", ".mp-filter-chip", page.locator(".mp-transfers-page .mp-filter-chip"));
  await pushSamples(segments, "transfers", ".mp-segmented-item", page.locator(".mp-transfers-page .mp-transfer-scope .mp-segmented-item"));
}

async function measureTrash(page: Page, width: number, icons: Sample[]): Promise<void> {
  await open(page, width, viewportHeight(width), "m4-writes");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
  await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible({ timeout: 10_000 });
  await pageSettled(page);
  await assertHeaderRow(page, `trash@${width}`);
  await pushSamples(icons, "trash", 'button[aria-label="刷新"]', page.getByRole("button", { name: "刷新", exact: true }));
}

async function measureShares(page: Page, width: number, chips: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, viewportHeight(width), "share-lifecycle");
  await signIn(page);
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.getByRole("heading", { name: "我的分享", exact: true })).toBeVisible({ timeout: 10_000 });
  await pageSettled(page);
  await assertHeaderRow(page, `shares@${width}`);
  await pushSamples(chips, "shares", ".mp-filter-chip", page.locator(".mp-shares-page .mp-filter-chip"));
  await pushSamples(icons, "shares", 'button[aria-label="刷新"]', page.getByRole("button", { name: "刷新", exact: true }));
}

async function measureDuplicates(page: Page, width: number, chips: Sample[], triggers: Sample[], segments: Sample[], icons: Sample[]): Promise<void> {
  await open(page, width, viewportHeight(width), "duplicates");
  await signIn(page);
  await page.getByRole("option", { name: /旅行照片/ }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
  await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 10_000 });
  await pageSettled(page);
  await assertHeaderRow(page, `duplicates@${width}`);
  await pushSamples(chips, "duplicates", ".mp-filter-chip", page.locator(".mp-duplicates-page .mp-filter-chip"));
  await pushSamples(segments, "duplicates", ".mp-segmented-item", page.locator(".mp-duplicates-controls .mp-segmented-item"));
  await pushSamples(icons, "duplicates", 'button[aria-label="重新扫描"]', page.locator('.mp-duplicates-header-actions button[aria-label="重新扫描"]'));

  // FB-18 / W1D-R4: wide keeps the selects in the filter row; compact moves them into the
  // title-row icon menu and keeps chips + scope on one line.
  const filterRow = await page.evaluate(() => {
    const row = document.querySelector<HTMLElement>(".mp-duplicates-filters");
    if (!row) return null;
    const visible = (el: Element) => {
      const rect = el.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0;
    };
    return {
      childrenTops: [...row.children].filter(visible).map((el) => el.getBoundingClientRect().top),
      selectTriggers: row.querySelectorAll(".mp-select-trigger").length,
    };
  });
  if (!filterRow) throw new Error(`duplicates@${width} filter row missing`);
  expect(filterRow.childrenTops.length, `duplicates@${width} filter row has children`).toBeGreaterThan(0);
  for (const top of filterRow.childrenTops) {
    expect(Math.abs(top - filterRow.childrenTops[0]!), `duplicates@${width} filter row children share one top`).toBeLessThanOrEqual(TOLERANCE);
  }
  if (width > 1120) {
    // LC-110: the ordered keep rules replaced the second select with a button.
    expect(filterRow.selectTriggers, `duplicates@${width} select stays in the filter row`).toBe(1);
    await expect(page.locator(".mp-duplicates-filters .mp-duplicates-rule-field .mp-btn")).toBeVisible();
    await pushSamples(triggers, "duplicates", ".mp-select-trigger", page.locator(".mp-duplicates-select-field .mp-select-trigger"));
    await expect(page.locator(".mp-duplicates-filter-trigger")).toHaveCount(0);
  } else {
    expect(filterRow.selectTriggers, `duplicates@${width} compact hides selects in the filter row`).toBe(0);
    await expect(page.locator(".mp-duplicates-header-actions .mp-duplicates-filter-trigger")).toBeVisible();
    const rowMetrics = await page.evaluate(() => {
      const row = [...document.querySelectorAll<HTMLElement>(".mp-duplicate-row")]
        .find((el) => el.getBoundingClientRect().height > 0);
      if (!row) return null;
      const rect = row.getBoundingClientRect();
      const open = row.querySelector<HTMLElement>(".mp-duplicate-open");
      const name = row.querySelector<HTMLElement>(".mp-duplicate-name");
      const path = row.querySelector<HTMLElement>(".mp-duplicate-path");
      const time = row.querySelector<HTMLElement>(".mp-duplicate-time");
      if (!open || !name || !path || !time) return { incomplete: true as const };
      const openRect = open.getBoundingClientRect();
      const tops = [name, path, time].map((el) => el.getBoundingClientRect().top);
      const clusters: number[] = [];
      for (const top of tops) if (!clusters.some((value) => Math.abs(value - top) <= 2)) clusters.push(top);
      return {
        incomplete: false as const,
        rowCenter: rect.top + rect.height / 2,
        openCenter: openRect.top + openRect.height / 2,
        clusters: clusters.length,
        pathTop: path.getBoundingClientRect().top,
        timeTop: time.getBoundingClientRect().top,
        openLabel: open.getAttribute("aria-label"),
        openClass: open.className,
      };
    });
    if (!rowMetrics || rowMetrics.incomplete) throw new Error(`duplicates@${width} row geometry missing`);
    expect(rowMetrics.clusters, `duplicates@${width} row has two text lines`).toBe(2);
    expect(Math.abs(rowMetrics.pathTop - rowMetrics.timeTop), `duplicates@${width} folder/date share one meta line`).toBeLessThanOrEqual(1);
    expect(Math.abs(rowMetrics.rowCenter - rowMetrics.openCenter), `duplicates@${width} open action vertically centred`).toBeLessThanOrEqual(2);
    expect(rowMetrics.openLabel).toBe("打开所在文件夹");
    expect(rowMetrics.openClass).toContain("mp-icon-button--sm");
  }
}

async function trayMetrics(page: Page, className: string): Promise<{ height: number; bottomOffset: number }> {
  const locator = await expectSingleOpenBar(page, className);
  await expect(locator.getByRole("button").first()).toBeVisible();
  return locator.evaluate((node) => {
    const rect = node.getBoundingClientRect();
    return { height: rect.height, bottomOffset: window.innerHeight - rect.bottom };
  });
}

for (const width of [1440, 980]) {
  test(`cons-r16 duplicates tray matches the Files selection tray at ${width}px`, async ({ page }) => {
    test.setTimeout(60_000);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await open(page, width, viewportHeight(width), "m7a");
    await signIn(page);
    await page.getByRole("option").first().click();
    const filesTray = await trayMetrics(page, "mp-selection-bar");

    await open(page, width, viewportHeight(width), "duplicates");
    await signIn(page);
    await page.getByRole("option", { name: /旅行照片/ }).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
    await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 10_000 });
    await pageSettled(page);
    const duplicatesTray = await trayMetrics(page, "mp-action-tray");
    await expect(await expectSingleOpenBar(page, "mp-action-tray")).toContainText("已标记");

    expect(Math.abs(duplicatesTray.height - filesTray.height),
      `duplicates tray height ${duplicatesTray.height} vs files ${filesTray.height}`).toBeLessThanOrEqual(TOLERANCE);
    expect(Math.abs(duplicatesTray.bottomOffset - filesTray.bottomOffset),
      `duplicates tray bottom ${duplicatesTray.bottomOffset} vs files ${filesTray.bottomOffset}`).toBeLessThanOrEqual(TOLERANCE);
  });
}

async function setupLibrary(page: Page, width: number): Promise<void> {
  await open(page, width, viewportHeight(width), "library");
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
  await assertHeaderRow(page, `library works@${width}`);

  await pushSamples(segments, "library", ".mp-segmented-item", page.locator(".mp-library-sticky .mp-segmented-item"));
  await pushSamples(chips, "library", ".mp-filter-chip", page.locator(".mp-library-state-chips .mp-filter-chip"));
  if (width > 1120) {
    await pushSamples(triggers, "library works", ".mp-sort-trigger", page.locator(".mp-library-facets .mp-sort-trigger"));
  }
  await pushSamples(triggers, "library pickers", ".mp-menu-trigger", page.locator(".mp-library-entity-pickers .mp-menu-trigger"));

  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "演员", exact: true }).click();
  await pageSettled(page);
  await assertHeaderRow(page, `library actors@${width}`);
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
  await open(page, width, viewportHeight(width), "m5b");
  await signIn(page);
  await page.getByRole("button", { name: /^云下载，\d+ 个活动任务$/ }).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await panel.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible({ timeout: 10_000 });
  await pageSettled(page);
  await assertHeaderRow(page, `cloud@${width}`);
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
  // UI-29: the toolbar only folds when buttons do not fit; at these widths no single-action fold exists.
  if (width <= 1120 && toolbarMore.length > 0) expectSquare(toolbarMore, 40, "toolbar more");
  return { chips, triggers, segments, icons, actions, toolbarMore };
}

for (const width of [1440, 980, 1680]) {
  test(`cons-r16 control size matrix at ${width}px`, async ({ page }) => {
    test.setTimeout(240_000);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await assertMatrix(page, width);
  });
}

test("cons_r16_bare_page_rule_on_a_component_part_is_reported", async ({ page }) => {
  await open(page, 1440, 900, "m5b");
  await signIn(page);
  expect(await bareRulesOnComponents(page)).toEqual([]);
  // `.mp-cloud-target small` is a real page rule; give it a component part to hit.
  await page.evaluate(() => {
    const host = document.createElement("div");
    host.className = "mp-cloud-target";
    host.innerHTML = '<small class="mp-radio-label">x</small><small class="mp-page-note">y</small><p class="mp-radio-text"><small>z</small></p>';
    document.body.append(host);
  });
  expect(await bareRulesOnComponents(page)).toEqual([
    "features/cloud-downloads/cloud.css: .mp-cloud-target small restyles .mp-radio-label",
    "features/cloud-downloads/cloud.css: .mp-cloud-target small restyles .mp-radio-text > small",
  ]);
});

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
  await page.getByRole("menuitem", { name: "新建子片单" }).click();
  const input = page.getByRole("textbox", { name: "片单名称" });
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

for (const width of [1440, 980]) {
  test(`cons-r16 search field shows one focus ring at ${width}px`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await open(page, width, viewportHeight(width), "m7a");
    await signIn(page);
    const input = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await input.focus();
    await expect(input).toBeFocused();
    const readStyles = () => page.evaluate(() => {
      const field = document.querySelector<HTMLInputElement>(".mp-search-field-input")!;
      const shell = field.closest<HTMLElement>(".mp-field-shell")!;
      const fieldStyle = getComputedStyle(field);
      const shellStyle = getComputedStyle(shell);
      return {
        outlineWidth: Number.parseFloat(fieldStyle.outlineWidth),
        outlineStyle: fieldStyle.outlineStyle,
        shellShadow: shellStyle.boxShadow,
      };
    });
    await expect.poll(async () => (await readStyles()).shellShadow, { timeout: 2_000 })
      .toContain("4px");
    const metrics = await readStyles();
    expect(metrics.outlineWidth, "inner input outline width").toBe(0);
    expect(metrics.outlineStyle).toBe("none");
    expect(metrics.shellShadow).not.toBe("none");
    expect(metrics.shellShadow).toContain("4px");
  });
}

test("cons_r16 checkbox box and label are vertically centred (<= 1px)", async ({ page }) => {
  test.setTimeout(240_000);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await setupLibrary(page, 1440);
  await page.getByRole("button", { name: "刮削全部未刮削" }).click();
  await confirmScrapeOptions(page);
  await openScrapePage(page);
  await expect(page.getByRole("region", { name: "查找进度" })).toBeVisible({ timeout: 15_000 });
  const result = await page.evaluate(() => {
    const visible = (el: Element) => {
      const rect = el.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0;
    };
    const rows = [...document.querySelectorAll<HTMLElement>(".mp-scrape-page .mp-checkbox")].filter(visible);
    const deltas = rows.map((checkbox) => {
      const box = checkbox.querySelector<HTMLElement>(".mp-checkbox-box")!.getBoundingClientRect();
      const label = checkbox.querySelector<HTMLElement>(".mp-checkbox-label")!.getBoundingClientRect();
      return Math.abs((box.top + box.height / 2) - (label.top + label.height / 2));
    });
    return { count: rows.length, maxDelta: deltas.length ? Math.max(...deltas) : null };
  });
  expect(result.count, "checkbox rows visible").toBeGreaterThan(0);
  expect(result.maxDelta ?? Number.POSITIVE_INFINITY, "max box/label centre delta").toBeLessThanOrEqual(1);
});
