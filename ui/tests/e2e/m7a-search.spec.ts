import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, searchState?: string) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const state = searchState ? `&searchState=${searchState}` : "";
  await page.goto(`/?scenario=m7a&chrome=hidden&delayMs=0${state}`);
  await page.getByRole("button", { name: "发起授权登录" }).click();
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

test("submitting a query routes to results with highlight, header meta and history", async ({ page }) => {
  await signIn(page);
  await field(page).fill("海边");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
  const option = page.getByRole("option", { name: /海边日记/ });
  await expect(option).toBeVisible();
  await expect(option.locator("mark.mp-search-mark")).toHaveText("海边");
  await expect(page.locator(".mp-search-results .mp-page-meta")).toHaveText("本地索引 · 1 个结果");
  // History records the submitted keyword only.
  await field(page).click();
  await expect(page.getByRole("dialog", { name: "原位搜索" }).getByText("海边")).toBeVisible();
  // AC-02: a normal search never calls the share service.
  expect(await page.evaluate(() => window.previewShareCalls?.resolve ?? 0)).toBe(0);
});

test("searchState=partial keeps local-index metadata in the header for zero hits", async ({ page }) => {
  await signIn(page, "partial");
  await field(page).fill("不存在内容");
  await page.keyboard.press("Enter");
  await expect(page.getByText("没有匹配结果")).toBeVisible();
  await expect(page.locator(".mp-search-results .mp-page-meta")).toHaveText("本地索引 · 0 个结果");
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
