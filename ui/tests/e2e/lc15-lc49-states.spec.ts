import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport, showCollectionTreeIfNeeded } from "./helpers/library";

// UI-19: this round's screenshots keep the app's own scrollbars visible.
test.use({
  locale: "zh-CN",
  timezoneId: "Asia/Singapore",
  deviceScaleFactor: 1,
  launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] },
});

const SHOTS_DIR = process.env.LC15_SHOTS_DIR || path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r8");
const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
] as const;
type Viewport = (typeof VIEWPORTS)[number];
const LOADING_COPY = "正在加载…";

test.beforeAll(() => {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
});

async function gotoScenario(page: Page, viewport: Viewport, extra: string): Promise<void> {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.getByRole("option").first()).toBeVisible();
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
}

/** The library with its 40 example works, after the reload that follows the import. */
async function openFilledLibrary(page: Page, viewport: Viewport, extra = ""): Promise<void> {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await openLibraryImport(page, viewport.width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
  await expect(page.getByText(/^发现 40 部作品/).first()).toBeVisible();
}

/** The named reads of the preview fail until they are taken out again (failOnDemand). */
const failing = (page: Page, ...methods: string[]) => page.evaluate((names) => { globalThis.previewFailing = names; }, methods);

const segment = (page: Page, name: string) => page.getByRole("group", { name: "影库分段" }).getByRole("button", { name, exact: true });
const errorState = (page: Page) => page.locator(".mp-error-state");
const retry = (page: Page) => page.getByRole("button", { name: "重试", exact: true });

for (const viewport of VIEWPORTS) {
  const { width } = viewport;
  const shot = (page: Page, name: string) => page.screenshot({ path: path.join(SHOTS_DIR, `${name}-${width}.png`), animations: "disabled" });

  for (const [name, id, row] of [["演员", "actors", ".mp-lib-actor"], ["系列", "series", ".mp-lib-entity-card"], ["厂商", "studios", ".mp-lib-entity-card"], ["标签", "tags", ".mp-lib-tag-row"]] as const) {
    test(`first read of ${name} fails at ${width}x${viewport.height}`, async ({ page }) => {
      test.setTimeout(60_000);
      // From the start: the reload after the import reads all entity lists, so a later switch would only fail a reload.
      await page.addInitScript(() => { globalThis.previewFailing = ["entitiesPage"]; });
      await openFilledLibrary(page, viewport);
      await segment(page, name).click();
      await expect(errorState(page)).toHaveCount(1);
      await expect(errorState(page)).toContainText("加载失败");
      await expect(errorState(page)).not.toHaveClass(/mp-error-state--inline/);
      await expect(page.locator(row)).toHaveCount(0);
      await expect(page.getByText("还没有可显示的条目", { exact: true })).toHaveCount(0);
      await expect(page.locator(".mp-library-page").getByText(/^\d+ (位|个)(演员|系列|厂商|标签)$/)).toHaveCount(0);
      await shot(page, `library-${id}-error`);
      await failing(page);
      await retry(page).click();
      await expect(page.locator(row).first()).toBeVisible();
      await expect(errorState(page)).toHaveCount(0);

      // A failed reload of rows that are there keeps them and says so above them.
      const rows = await page.locator(row).count();
      await segment(page, "作品").click();
      await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
      await failing(page, "entitiesPage");
      await segment(page, name).click();
      await expect(errorState(page)).toHaveClass(/mp-error-state--inline/);
      await expect(page.locator(row)).toHaveCount(rows);
      if (id === "actors") await shot(page, "library-actors-reload-error");
    });
  }

  test(`U3 the first page of an actor fails at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openFilledLibrary(page, viewport);
    await segment(page, "演员").click();
    await expect(page.locator(".mp-lib-actor")).toHaveCount(12);
    await failing(page, "worksPage");
    await page.locator('.mp-lib-actor[data-entity-id="101"]').dblclick();
    await expect(page.locator(".mp-lib-entity-header")).toBeVisible();
    await expect(errorState(page)).toHaveCount(1);
    await expect(errorState(page)).toContainText("暂时无法读取影库");
    await expect(page.locator(".mp-work-poster-card")).toHaveCount(0);
    await shot(page, "library-actor-page-error");
    await failing(page);
    await retry(page).click();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
    await expect(errorState(page)).toHaveCount(0);
  });

  test(`U3 the first page of a state chip fails at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openFilledLibrary(page, viewport);
    await failing(page, "worksPage");
    await page.getByRole("group", { name: "刮削状态" }).getByRole("button", { name: /^未刮削/ }).click();
    await expect(errorState(page)).toHaveCount(1);
    await expect(page.locator(".mp-work-poster-card")).toHaveCount(0);
    await shot(page, "library-filter-error");
    await failing(page);
    await retry(page).click();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
    await expect(errorState(page)).toHaveCount(0);
  });

  test(`U3 a later page fails and the rows stay at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openFilledLibrary(page, viewport, "&libraryFail=append");
    const line = page.locator(".mp-library-page").getByText("加载更多作品失败，请重试。", { exact: true }).first();
    await expect(async () => {
      await page.locator(".mp-work-poster-card").last().scrollIntoViewIfNeeded();
      await page.mouse.wheel(0, 2_000);
      await expect(retry(page)).toBeVisible({ timeout: 500 });
    }).toPass({ timeout: 15_000 });
    await expect(line).toBeVisible();
    await expect(page.locator(".mp-work-poster-card").first()).toBeAttached();
    await retry(page).scrollIntoViewIfNeeded();
    await shot(page, "library-later-page-error");
    await retry(page).click();
    await expect(retry(page)).toHaveCount(0);
  });

  test(`U4 a list of 片单 fails at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openFilledLibrary(page, viewport);
    await segment(page, "片单").click();
    await showCollectionTreeIfNeeded(page, width);
    await failing(page, "listItems");
    await page.getByRole("treeitem", { name: "预览片单" }).getByRole("button", { name: "预览片单", exact: true }).click();
    await expect(errorState(page)).toHaveCount(1);
    await expect(errorState(page)).toContainText("无法加载片单");
    await expect(page.getByText("0 部", { exact: false })).toHaveCount(0);
    await shot(page, "collections-list-error");
    await failing(page);
    await retry(page).click();
    await expect(page.locator(".mp-collections-content .mp-work-poster-card").first()).toBeVisible();
    await expect(errorState(page)).toHaveCount(0);
  });

  test(`U5 刷新 of 片单 fails and the lists stay at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openFilledLibrary(page, viewport);
    await segment(page, "片单").click();
    const list = page.locator(".mp-collections-content").getByText("预览片单", { exact: true }).first();
    await expect(list).toBeVisible();
    await failing(page, "listTree");
    await page.locator(".mp-collections-content").getByRole("button", { name: "刷新", exact: true }).click();
    await expect(page.getByText("刷新片单失败，请重试。", { exact: true }).first()).toBeVisible();
    await expect(list).toBeVisible();
    await shot(page, "collections-refresh-error");
    await failing(page);
    await retry(page).click();
    await expect(page.getByText("刷新片单失败，请重试。", { exact: true })).toHaveCount(0);
    await expect(list).toBeVisible();
  });

  test(`LC-49 works error state at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(60_000);
    await gotoScenario(page, viewport, "&libraryFail=works");
    // A failed first works read with nothing to show is the shared error state with 重试,
    // never 影库里还没有作品.
    await expect(page.locator(".mp-error-state")).toBeVisible();
    await expect(page.locator(".mp-error-state")).toContainText("暂时无法读取影库");
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "影库里还没有作品", exact: true })).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOTS_DIR, `library-works-error-${width}.png`), animations: "disabled" });
    // 重试 reads the works again; the second call succeeds and the empty library landing shows.
    await page.getByRole("button", { name: "重试", exact: true }).click();
    await expect(page.getByRole("heading", { name: "影库里还没有作品", exact: true })).toBeVisible();
    await expect(page.locator(".mp-error-state")).toHaveCount(0);
  });

  test(`LC-49 collections loading and error states at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(90_000);
    // First 片单 read still open: the shared loading state after the usual delay, never the empty state.
    await gotoScenario(page, viewport, "&collectionsDelayMs=8000");
    await page.getByRole("group", { name: "影库分段" }).getByRole("button", { name: "片单", exact: true }).click();
    await expect(page.getByRole("status", { name: LOADING_COPY })).toBeVisible();
    await expect(page.getByRole("heading", { name: "还没有本地片单", exact: true })).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOTS_DIR, `collections-loading-${width}.png`), animations: "disabled" });

    // A failed first 片单 read with nothing to show is the shared error state with 重试.
    // From the start: the library reads the tree ahead when it opens, so a later switch comes too late.
    await page.addInitScript(() => { globalThis.previewFailing = ["listTree"]; });
    await gotoScenario(page, viewport, "");
    await page.getByRole("group", { name: "影库分段" }).getByRole("button", { name: "片单", exact: true }).click();
    await expect(page.locator(".mp-error-state")).toBeVisible();
    await expect(page.locator(".mp-error-state")).toContainText("无法加载片单");
    await expect(page.locator(".mp-cinema-meta")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "还没有本地片单", exact: true })).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOTS_DIR, `collections-error-${width}.png`), animations: "disabled" });
    // 重试 reads the tree again; the empty account now shows the real empty state.
    await failing(page);
    await page.getByRole("button", { name: "重试", exact: true }).click();
    await expect(page.getByRole("heading", { name: "还没有本地片单", exact: true })).toBeVisible();
    await expect(page.locator(".mp-error-state")).toHaveCount(0);
  });
}
