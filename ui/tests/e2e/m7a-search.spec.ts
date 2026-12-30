import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, searchState?: string, extra = "", viewport = { width: 1440, height: 900 }) {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion: "reduce" });
  const state = searchState ? `&searchState=${searchState}` : "";
  await page.goto(`/?scenario=m7a&chrome=hidden&delayMs=0${state}${extra}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const field = (page: Page) => page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });

test("the toolbar search field replaces the temporary account text", async ({ page }) => {
  await signIn(page);
  await expect(field(page)).toBeVisible();
  await expect(field(page)).toHaveAttribute("placeholder", "搜索云盘文件、文件夹");
  await expect(page.locator(".mp-toolbar-account")).toHaveCount(0);
  // Account identity now lives on the temporary logout control (M7-D03).
  await expect(page.getByRole("button", { name: "退出登录" })).toHaveAttribute("title", /演示账号/);
});

test("Ctrl+F opens the in-place overlay; Esc closes it without touching the page", async ({ page }) => {
  await signIn(page);
  await page.keyboard.press("Control+f");
  const overlay = page.getByRole("dialog", { name: "原位搜索" });
  await expect(overlay).toBeVisible();
  await expect(overlay.getByText("搜索历史")).toBeVisible();
  await expect(overlay.getByRole("group", { name: "按类型或状态筛选" })).toBeVisible();
  // DESIGN-PREF-42: uniform 520 px overlay width at 1440.
  await expect(overlay).toHaveJSProperty("offsetWidth", 520);
  await expect(overlay.getByRole("button", { name: "分享", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(overlay).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
});

test("fb_1a_no_item_count_under_titles: search results keep highlight and history", async ({ page }) => {
  await signIn(page);
  await field(page).fill("海边");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
  const option = page.getByRole("option", { name: /海边日记/ });
  await expect(option).toBeVisible();
  await expect(option.locator("mark.mp-search-mark")).toHaveText("海边");
  await expect(page.locator(".mp-search-results .mp-page-meta")).toHaveCount(0);
  // History records the submitted keyword only.
  await field(page).click();
  await expect(page.getByRole("dialog", { name: "原位搜索" }).getByText("海边")).toBeVisible();
  // AC-02: a normal search never calls the share service.
  expect(await page.evaluate(() => window.previewShareCalls?.resolve ?? 0)).toBe(0);
});

test("searchState=partial keeps the empty result state without a title count", async ({ page }) => {
  await signIn(page, "partial");
  await field(page).fill("不存在内容");
  await page.keyboard.press("Enter");
  await expect(page.getByText("没有匹配结果")).toBeVisible();
  await expect(page.locator(".mp-search-results .mp-page-meta")).toHaveCount(0);
});

test("searchState=building shows non-blocking banner with results visible; searchState=failed offers retry", async ({ page }) => {
  await signIn(page, "building");
  await field(page).fill("海边");
  await page.keyboard.press("Enter");
  await expect(page.getByText(/索引建立中，已索引 9 项，结果可能不完整/)).toBeVisible();
  await expect(page.getByRole("option", { name: /海边日记/ })).toBeVisible();
  await expect(page.getByText("本地索引尚未建立")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "取消构建" })).toBeVisible();
  await page.getByRole("button", { name: "取消构建" }).click();
  await signIn(page, "failed");
  await field(page).fill("海边");
  await page.keyboard.press("Enter");
  await expect(page.getByText(/索引建立失败：/)).toBeVisible();
  await expect(page.getByRole("button", { name: "重试" })).toBeVisible();
});

test("searchState=notbuilt shows the empty state with 建立索引 when nothing is queryable and idle", async ({ page }) => {
  await signIn(page, "notbuilt");
  await field(page).fill("海边");
  await page.keyboard.press("Enter");
  await expect(page.getByText("本地索引尚未建立")).toBeVisible();
  await expect(page.getByRole("button", { name: "建立索引" })).toBeVisible();
});

test("chips are exclusive, gated by supportedFilters and re-query the keyword", async ({ page }) => {
  await signIn(page);
  await field(page).fill("海");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("option", { name: /海边日记/ }).first()).toBeVisible();
  await page.getByRole("button", { name: "图片", exact: true }).click();
  await expect(page.getByRole("option", { name: /海岸日出/ }).first()).toBeVisible();
  await expect(page.getByRole("option", { name: /海边日记/ })).toHaveCount(0);
  await page.getByRole("button", { name: "图片", exact: true }).click();
  await expect(page.getByRole("option", { name: /海边日记/ }).first()).toBeVisible();
});

test("E1: double-clicking or pressing Enter on a folder hit opens the folder itself with its real breadcrumb", async ({ page }) => {
  await signIn(page);
  await field(page).fill("海岸与灯塔");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "“海岸与灯塔” 的搜索结果" })).toBeVisible();

  const folderHit = page.getByRole("option", { name: /海岸与灯塔/ }).first();
  await expect(folderHit).toBeVisible();
  await folderHit.dblclick();

  await expect(page.getByRole("heading", { name: "海岸与灯塔", exact: true })).toBeVisible();
  const breadcrumb = page.getByRole("navigation", { name: "目录路径" });
  await expect(breadcrumb).toContainText("全部文件");
  await expect(breadcrumb).toContainText("旅行照片");
  await expect(breadcrumb).toContainText("海岸与灯塔");
  await expect(page.getByRole("option", { name: /灯塔晨光\.jpg/ })).toBeVisible();
  const scrollTop = await page.getByTestId("content-scroll").evaluate((el) => el.scrollTop);
  expect(scrollTop).toBe(0);

  // Enter key on a folder hit also opens the folder itself.
  await field(page).fill("旅行照片");
  await page.keyboard.press("Enter");
  const travelHit = page.getByRole("option", { name: /旅行照片/ }).first();
  await expect(travelHit).toBeVisible();
  await travelHit.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  await expect(page.getByRole("option", { name: /海湾清晨\.jpg/ })).toBeVisible();
});

// R59-E (SRC-B03): the results page runs the shared Files selection bar; no ad-hoc toolbar.
const barGeometry = (page: Page) => page.locator('.mp-selection-bar[data-open="true"]')
  .evaluate((node) => {
    const rect = node.getBoundingClientRect();
    return { centerX: rect.x + rect.width / 2, bottom: rect.y + rect.height, height: rect.height };
  });

async function selectOneHit(page: Page) {
  await field(page).fill("海边");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
  await expect(page.locator(".mp-search-result-actions")).toHaveCount(0);
  await page.getByRole("option", { name: /海边日记/ }).first().click();
  return barGeometry(page);
}

for (const width of [1440, 980]) {
  test(`R59-E SRC-B03: the search selection bar matches the Files bar geometry at ${width}`, async ({ page }) => {
    await signIn(page, undefined, "", { width, height: 900 });
    const searchBar = await selectOneHit(page);
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "全部文件" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("option", { name: /海边日记/ }).first().click();
    const filesBar = await barGeometry(page);
    // Same component, same bottom-centre slot of the main column (the bar is fixed
    // at the shared --main-col-center with a 40px floor).
    expect(Math.abs(filesBar.centerX - searchBar.centerX)).toBeLessThan(1);
    expect(Math.abs(filesBar.bottom - searchBar.bottom)).toBeLessThan(1);
    expect(Math.abs(filesBar.bottom - (900 - 40))).toBeLessThan(1);
    expect(filesBar.height).toBe(56);
  });
}

// R59-E (SRC-B04/B05, N1/N2): folder hit opens from the local mirror; back restores the cached page.
test("R59-E: folder hit opens without a remote detail or a root reload, and 返回搜索结果 reuses the cached results", async ({ page }) => {
  await signIn(page, undefined, "&driveTest=1");
  await field(page).fill("海岸与灯塔");
  await page.keyboard.press("Enter");
  const folderHit = page.getByRole("option", { name: /海岸与灯塔/ }).first();
  await expect(folderHit).toBeVisible();
  const queriesBefore = await page.evaluate(() => window.previewSearchCalls!.query);
  const rootLoadsBefore = await page.evaluate(() =>
    window.previewDriveTest!.calls.filter((call) => call.parentId === null).length);

  await folderHit.dblclick();
  await expect(page.getByRole("heading", { name: "海岸与灯塔", exact: true })).toBeVisible();
  await expect(page.getByRole("option", { name: /灯塔晨光\.jpg/ })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "目录路径" })).toContainText("旅行照片");

  // N1: only the local-mirror read ran for this folder; no remote detail round trip.
  const detailCalls = await page.evaluate(() =>
    window.previewDriveTest!.gets.filter((get) => get.entryId === "travel-folder-sub"));
  expect(detailCalls.length).toBeGreaterThan(0);
  expect(detailCalls.every((get) => get.localOnly)).toBe(true);
  // N1: no contentRevision invalidation — the root list was not re-fetched.
  const rootLoadsAfter = await page.evaluate(() =>
    window.previewDriveTest!.calls.filter((call) => call.parentId === null).length);
  expect(rootLoadsAfter).toBe(rootLoadsBefore);

  // N2: back returns to the cached results instantly with zero re-queries.
  await page.getByRole("button", { name: "返回搜索结果" }).click();
  await expect(page.getByRole("heading", { name: "“海岸与灯塔” 的搜索结果" })).toBeVisible();
  await expect(page.getByRole("option", { name: /海岸与灯塔/ }).first()).toBeVisible();
  const queriesAfter = await page.evaluate(() => window.previewSearchCalls!.query);
  expect(queriesAfter).toBe(queriesBefore);
});

test("BRW-B17 search-origin back respects depth", async ({ page }) => {
  await signIn(page);
  await field(page).fill("旅行照片");
  await page.keyboard.press("Enter");
  const originHit = page.getByRole("option", { name: /旅行照片/ }).first();
  await expect(originHit).toBeVisible();

  // Open origin folder A from search results: title-row back offers 返回搜索结果.
  await originHit.dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "返回搜索结果" })).toBeVisible();
  await expect(page.getByRole("button", { name: "返回上一级" })).toHaveCount(0);

  // Drill into subfolder B: back must step up one level (返回上一级), not jump back to search.
  const subfolder = page.getByRole("option", { name: /海岸与灯塔/ }).first();
  await expect(subfolder).toBeVisible();
  await subfolder.dblclick();
  await expect(page.getByRole("heading", { name: "海岸与灯塔", exact: true })).toBeVisible();
  await expect(page.getByRole("option", { name: /灯塔晨光\.jpg/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "返回搜索结果" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "返回上一级" })).toBeVisible();

  // First back lands on origin folder A, which now offers 返回搜索结果 again.
  await page.getByRole("button", { name: "返回上一级" }).click();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "返回搜索结果" })).toBeVisible();

  // Second back returns to the search results.
  await page.getByRole("button", { name: "返回搜索结果" }).click();
  await expect(page.getByRole("heading", { name: "“旅行照片” 的搜索结果" })).toBeVisible();
});

test("LC-141 title-only alert dialog keeps at least 18 px gap between title and buttons", async ({ page }) => {
  await signIn(page);
  await field(page).fill("海边");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
  await field(page).click();
  const overlay = page.getByRole("dialog", { name: "原位搜索" });
  await expect(overlay.getByText("搜索历史")).toBeVisible();
  await overlay.getByRole("button", { name: "清空", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "确认清空本机搜索历史？" });
  await expect(confirm).toBeVisible();
  const gap = await confirm.evaluate((el) => {
    const title = el.querySelector(".mp-dialog-header h2")!.getBoundingClientRect();
    const button = el.querySelector(".mp-dialog-footer button")!.getBoundingClientRect();
    return button.top - title.bottom;
  });
  expect(gap).toBeGreaterThanOrEqual(18);
});
