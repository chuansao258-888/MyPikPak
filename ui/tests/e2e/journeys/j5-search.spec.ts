import { expect, test, type Page } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

const searchField = (page: Page) => page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });

const barGeometry = (page: Page) =>
  page.locator('.mp-selection-bar[data-open="true"]').evaluate((node) => {
    const rect = node.getBoundingClientRect();
    return { centerX: rect.x + rect.width / 2, bottom: rect.y + rect.height, height: rect.height };
  });

for (const vp of VIEWPORTS) {
  test(`SRC-B03..B07: search shares cards/SelectionActionBar geometry, multi-selects, opens folder without loading flash, and back restores cached results (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    // Measure Files SelectionActionBar geometry first, then deselect so only one bar is open during search.
    await page.getByRole("option", { name: /海边日记/ }).first().click();
    const filesBar = await barGeometry(page);
    await page.getByRole("option", { name: /海边日记/ }).first().click({ modifiers: ["Control"] });
    await expect(page.locator('.mp-selection-bar[data-open="true"]')).toHaveCount(0);

    // Run search query.
    await searchField(page).fill("海");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();

    // SRC-B03: uses shared cards/thumbnails and same SelectionActionBar geometry as Files.
    await expect(page.locator(".mp-search-results .mp-file-card").first()).toBeVisible();
    await page.locator(".mp-search-results").getByRole("option", { name: /海边日记/ }).first().click();
    const searchBar = await barGeometry(page);
    expect(Math.abs(filesBar.centerX - searchBar.centerX)).toBeLessThan(1);
    expect(Math.abs(filesBar.bottom - searchBar.bottom)).toBeLessThan(1);
    expect(filesBar.height).toBe(56);

    // Multi-select in search results.
    await page.getByRole("option", { name: /海岸日出/ }).first().click({ modifiers: ["Control"] });
    await expect(page.getByText("已选 2 项")).toBeVisible();

    // Record scroll and query count before opening folder hit.
    const queryCallsBeforeOpen = await page.evaluate(() => window.previewSearchCalls?.query ?? 0);
    const scroller = page.getByTestId("content-scroll");
    const savedScroll = await scroller.evaluate((el) => {
      el.scrollTop = 48;
      el.dispatchEvent(new Event("scroll"));
      return el.scrollTop;
    });

    // SRC-B04: folder hit opens that folder immediately without loading state.
    const folderHit = page.getByRole("option", { name: /海岸与灯塔/ }).first();
    await folderHit.dblclick();
    await expect(page.getByRole("heading", { name: "海岸与灯塔", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "正在读取目录" })).toHaveCount(0);

    // SRC-B05: back returns to cached results and scroll with zero new search requests.
    await page.getByRole("button", { name: "返回搜索结果" }).click();
    await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
    const queryCallsAfterBack = await page.evaluate(() => window.previewSearchCalls?.query ?? 0);
    expect(queryCallsAfterBack).toBe(queryCallsBeforeOpen);
    await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(savedScroll);
  });
}
