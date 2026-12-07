import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, scenario: string, width: number) {
  await page.setViewportSize({ width, height: width < 1000 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("uxc_a_compact_toolbar_keeps_upload_at_980", async ({ page }) => {
  await signIn(page, "m5b", 980);

  // Upload is the one primary action and stays on the toolbar.
  const upload = page.getByRole("button", { name: "上传", exact: true });
  await expect(upload).toBeVisible();

  // Cloud download and new folder move into More; sort and upload do not.
  const more = page.getByRole("button", { name: "更多操作", exact: true });
  await more.click();
  const menu = page.getByRole("menu", { name: "更多操作" });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "云下载", exact: true })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "新建文件夹", exact: true })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "排序", exact: true })).toHaveCount(0);
  await expect(menu.getByRole("menuitem", { name: "上传", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");

  // Sort is an icon button on the title row, before the view toggle, and opens the sort menu at once.
  const trailing = page.locator(".mp-page-header-trailing");
  const sort = trailing.getByRole("button", { name: "排序", exact: true });
  await expect(sort).toBeVisible();
  const [sortBox, toggleBox] = await Promise.all([
    sort.boundingBox(), trailing.locator(".mp-view-toggle").boundingBox(),
  ]);
  expect(sortBox!.x + sortBox!.width).toBeLessThanOrEqual(toggleBox!.x);

  await sort.click();
  await expect(page.locator(".mp-sort-popover")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator(".mp-sort-popover")).toHaveCount(0);
  await expect(sort).toBeFocused();

  // Wide mode is unchanged: the text sort trigger stays in the title row.
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(page.locator(".mp-sort-trigger")).toBeVisible();
  await expect(page.locator(".mp-sort-icon")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "上传", exact: true })).toBeVisible();
});

test("uxc_b_root_has_no_location_row", async ({ page }) => {
  for (const width of [1440, 980]) {
    await signIn(page, "m7a", width);

    // The root title already says where we are; no path row repeats it.
    await expect(page.getByText("云盘 / 根目录", { exact: true })).toHaveCount(0);
    await expect(page.locator(".mp-breadcrumb-row")).toHaveCount(0);
    await expect(page.getByRole("navigation", { name: "目录路径" })).toHaveCount(0);
    await expect(page.locator(".mp-filter-chip").first()).toBeVisible();

    // A subdirectory still starts its path at 全部文件.
    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    const breadcrumb = page.getByRole("navigation", { name: "目录路径" });
    await expect(breadcrumb).toBeVisible();
    await expect(breadcrumb.getByRole("button", { name: "全部文件" })).toBeEnabled();
    await expect(breadcrumb.locator('[aria-current="location"]')).toHaveText("旅行照片");
  }
});

test("uxc_a_compact_cloud_download_stays_on_pages_without_more_at_980", async ({ page }) => {
  await signIn(page, "m5b", 980);
  // Only the Files group fills the compact More menu; elsewhere cloud download must stay reachable.
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "更多操作", exact: true })).toHaveCount(0);
  await expect(page.locator(".mp-toolbar").getByRole("button", { name: "云下载", exact: true })).toBeVisible();
  await expect(page.locator(".mp-toolbar").getByRole("button", { name: "上传", exact: true })).toBeVisible();
});
