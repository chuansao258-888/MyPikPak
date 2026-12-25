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
  test(`BRW-B18: sidebar 全部文件 returns from a search-origin folder to drive root (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    const field = searchField(page);
    await field.fill("海");
    await field.press("Enter");
    await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
    await page.locator(".mp-search-results").getByRole("option", { name: /海岸与灯塔/ }).first().dblclick();
    await expect(page.getByRole("heading", { name: "海岸与灯塔", exact: true })).toBeVisible();

    await page.getByRole("button", { name: "返回搜索结果" }).click();
    await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "全部文件", exact: true }).click();

    // UXC-B: the root title names the location, so no location row is shown.
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.getByText("云盘 / 根目录", { exact: true })).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "海岸与灯塔", exact: true })).toHaveCount(0);
    await expect(page.getByRole("option", { name: /旅行照片/ })).toBeVisible();
    await expect(page.getByRole("option", { name: /海边日记/ })).toBeVisible();
  });

  test(`BRW-B18 control: Files browsing location survives a page switch (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "传输", exact: true }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "全部文件", exact: true }).click();

    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
    await expect(page.getByRole("option", { name: /海湾清晨/ })).toBeVisible();
  });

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

  test(`AC-C07: search context menu and collection membership (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    await searchField(page).fill("海");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();

    const results = page.locator(".mp-search-results");
    if (vp.width === 980) await page.getByRole("button", { name: "列表视图" }).click();
    const hit = results.getByRole("option", { name: /海边日记/ }).first();
    const second = results.getByRole("option", { name: /海岸日出/ }).first();
    const menu = page.getByRole("menu", { name: "条目操作" });

    // Right-click opens the entry context menu.
    await hit.click({ button: "right" });
    await expect(menu).toBeVisible();
    await expect(menu.getByRole("menuitem", { name: "打开所在文件夹" })).toBeVisible();
    const singleBarNames = await page.locator(".mp-selection-bar[data-open='true'] button").evaluateAll((buttons) =>
      buttons.map((button) => button.getAttribute("aria-label") ?? button.getAttribute("title")));
    const singleMenuNames = await menu.getByRole("menuitem").allTextContents();
    expect(singleMenuNames.map((name) => name.trim())).toEqual(expect.arrayContaining(singleBarNames));

    // Escape closes it and restores focus to the hit.
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
    await expect(hit).toBeFocused();

    // Shift+F10 exposes the same single-item action.
    await hit.press("Shift+F10");
    await expect(menu.getByRole("menuitem", { name: "打开所在文件夹" })).toBeVisible();
    await page.keyboard.press("Escape");

    // Multi-selection keeps the batch menu but hides the single-item action.
    await second.click({ modifiers: ["Control"] });
    await hit.press("Shift+F10");
    await expect(menu).toBeVisible();
    await expect(hit).toHaveAttribute("aria-selected", "true");
    await expect(second).toHaveAttribute("aria-selected", "true");
    await expect(menu.getByRole("menuitem", { name: "打开所在文件夹" })).toHaveCount(0);
    const multiBarNames = await page.locator(".mp-selection-bar[data-open='true'] button").evaluateAll((buttons) =>
      buttons.map((button) => button.getAttribute("aria-label") ?? button.getAttribute("title")));
    const multiMenuNames = await menu.getByRole("menuitem").allTextContents();
    expect(multiMenuNames.map((name) => name.trim())).toEqual(expect.arrayContaining(multiBarNames));
    await menu.getByRole("menuitem", { name: "加入片单" }).click(); await page.getByRole("menuitem", { name: "选择片单…" }).click();

    // Create a new collection and commit membership via the app-owned picker.
    const dialog = page.getByRole("dialog", { name: "加入片单" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("textbox", { name: "新片单名称" }).fill("归类验证");
    await dialog.getByRole("button", { name: "新建片单" }).click();
    await dialog.getByRole("button", { name: "完成" }).click();
    await expect(dialog).toHaveCount(0);

    // The collection and its member are visible on the collections page.
    // LIB-B04: collections live in the 影库 page's 片单 segment.
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    if (vp.width <= 1024) {
      const showTree = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" });
      await showTree.waitFor({ state: "visible" }); await showTree.click();
    }
    const collection = page.locator(".mp-collections");
    await collection.getByRole("button", { name: "归类验证", exact: true }).click();
    await expect(collection.getByRole("option", { name: /海边日记/ })).toBeVisible();
    await expect(collection.getByRole("option", { name: /海岸日出/ })).toBeVisible();
  });
}

for (const vp of VIEWPORTS) {
  test(`SRC-B14 sidebar destinations clear search without stealing focus, result navigation preserves it (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    const field = searchField(page);
    const sidebar = page.getByRole("navigation", { name: "主导航" });
    const submitSearch = async () => {
      await field.click();
      await field.fill("海");
      await field.press("Enter");
      await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
    };
    const expectCleared = async () => {
      await expect(field).toHaveValue("");
      await expect(field).not.toBeFocused();
      await expect(field).toHaveAttribute("placeholder", "搜索云盘文件、文件夹");
      await expect(page.locator(".mp-search-overlay")).toHaveCount(0);
      await expect(page.locator(".mp-search-results")).toHaveCount(0);
    };

    for (const destination of ["全部文件", "传输", "回收站"]) {
      await submitSearch();
      await sidebar.getByRole("button", { name: destination, exact: true }).click();
      if (destination !== "全部文件") await expect(page.getByRole("heading", { name: destination, exact: true })).toBeVisible();
      await expectCleared();
    }

    await submitSearch();
    const folderHit = page.locator(".mp-search-results").getByRole("option", { name: /海岸与灯塔/ }).first();
    await folderHit.dblclick();
    await expect(page.getByRole("button", { name: "返回搜索结果" })).toBeVisible();
    await expect(field).toHaveValue("海");
    await page.getByRole("button", { name: "返回搜索结果" }).click();
    await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
    await expect(field).toHaveValue("海");

    await sidebar.getByRole("button", { name: "全部文件", exact: true }).click();
    await expectCleared();
    await field.click();
    await field.fill("draft");
    await sidebar.getByRole("button", { name: "全部文件", exact: true }).click();
    await expectCleared();
  });
}


test("search reveal opens the parent and selects the result", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await searchField(page).fill("海岸与灯塔");
  await page.keyboard.press("Enter");
  const hit = page.locator(".mp-search-results").getByRole("option", { name: /海岸与灯塔/ }).first();
  await hit.click({ button: "right" });
  const menu = page.getByRole("menu", { name: "条目操作" });
  await expect(menu.getByRole("menuitem", { name: "打开所在文件夹" })).toBeVisible();
  await page.screenshot({ path: "C:/Users/guany/AppData/Local/Temp/claude/s/391186380699/scratchpad/search-reveal-menu.png", animations: "disabled" });
  await menu.getByRole("menuitem", { name: "打开所在文件夹" }).click();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  await expect(page.getByRole("option", { name: /海岸与灯塔/ }).first()).toHaveAttribute("aria-selected", "true");
  await page.getByRole("button", { name: "返回搜索结果" }).click();
  await expect(page.getByRole("heading", { name: "“海岸与灯塔” 的搜索结果" })).toBeVisible();
});
