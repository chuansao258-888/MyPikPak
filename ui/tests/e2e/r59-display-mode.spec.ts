import { expect, test } from "@playwright/test";

test("R59-D: per-folder sort and view memory persists across navigation and reload", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m2&chrome=hidden&delayMs=0");
  await page.evaluate(() => window.localStorage.clear());
  await page.reload();

  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  // Default sort on unsaved root is 修改时间（最新优先）.
  await expect(page.locator(".mp-sort-trigger")).toContainText("修改时间（最新优先）");

  // Enter folder A ("旅行照片") and change sort to 名称（升序） and view to list.
  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  await expect(page.locator(".mp-sort-trigger")).toContainText("修改时间（最新优先）");

  await page.locator(".mp-sort-trigger").click();
  await page.getByRole("menuitemradio", { name: "名称（升序）" }).click();
  await expect(page.locator(".mp-sort-trigger")).toContainText("名称（升序）");

  await page.getByRole("button", { name: "列表视图" }).click();
  await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");

  // Wait > 300 ms debounce for persistence.
  await page.waitForTimeout(450);

  // Navigate back to root (folder B): root remains default (修改时间（最新优先）, grid).
  await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.locator(".mp-sort-trigger")).toContainText("修改时间（最新优先）");
  await expect(page.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");

  // Re-enter folder A: uses A's saved sort & view.
  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.locator(".mp-sort-trigger")).toContainText("名称（升序）");
  await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");

  // Reload page and re-enter folder A: persistence across reload.
  await page.reload();
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.locator(".mp-sort-trigger")).toContainText("修改时间（最新优先）");

  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.locator(".mp-sort-trigger")).toContainText("名称（升序）");
  await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
});

test("DSP-B05: search uses the search display row and navigating search -> folder -> search never changes any folder row", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
  await page.evaluate(() => window.localStorage.clear());
  await page.reload();

  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  // Set root folder to list view; wait > 300ms debounce.
  await page.getByRole("button", { name: "列表视图" }).click();
  await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
  await page.waitForTimeout(450);

  // Search for "海岸与灯塔": search uses its own 'search' row (defaults to grid view).
  const searchField = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await searchField.fill("海岸与灯塔");
  await searchField.press("Enter");
  await expect(page.getByRole("heading", { name: "“海岸与灯塔” 的搜索结果" })).toBeVisible();
  await expect(page.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");

  // Open the folder hit from search -> folder defaults to grid view, then switch folder to list view.
  await page.getByRole("option", { name: /海岸与灯塔/ }).first().dblclick();
  await expect(page.getByRole("heading", { name: "海岸与灯塔", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "列表视图" }).click();
  await page.waitForTimeout(450);

  // Return to search via the title-row back button: search stays in grid view (unaffected by folder).
  await page.getByRole("button", { name: "返回搜索结果" }).click();
  await expect(page.getByRole("heading", { name: "“海岸与灯塔” 的搜索结果" })).toBeVisible();
  await expect(page.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");

  // Navigate back to 全部文件 root: first click switches from search to files, then breadcrumb/second click returns to root.
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "全部文件" }).click();
  await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
});
