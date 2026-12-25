import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, scenario: string, width: number, extraQuery = "") {
  await page.setViewportSize({ width, height: width < 1000 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${extraQuery}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("uxc_a_compact_toolbar_keeps_upload_at_980", async ({ page }) => {
  await signIn(page, "m5b", 980);

  // Upload is the one primary action and stays on the toolbar.
  const upload = page.getByRole("button", { name: "上传", exact: true });
  await expect(upload).toBeVisible();

  // UI-29: they all fit, so nothing folds; side by side, inside the window, in one row.
  await expect(page.getByRole("button", { name: "更多操作", exact: true })).toHaveCount(0);
  const boxes = await Promise.all(["新建文件夹", "云下载", "上传"].map(async (name) => {
    const button = page.getByRole("button", { name, exact: true });
    await expect(button).toBeVisible();
    return (await button.boundingBox())!;
  }));
  for (const [left, right] of [[boxes[0]!, boxes[1]!], [boxes[1]!, boxes[2]!]] as const) {
    expect(left.x + left.width).toBeLessThanOrEqual(right.x);
    expect(Math.abs(left.y - right.y)).toBeLessThanOrEqual(1);
  }
  expect(boxes[2]!.x + boxes[2]!.width).toBeLessThanOrEqual(980);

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

    // UI-R68a: 最近添加 and 已加星标 roots align with 全部文件 — no repeated path row.
    await signIn(page, "m7a", width, "&facetDrill=1");
    const nav = page.getByRole("navigation", { name: "主导航" });
    for (const facet of ["最近添加", "已加星标"]) {
      await nav.getByRole("button", { name: facet, exact: true }).click();
      await expect(page.getByRole("heading", { name: facet, exact: true })).toBeVisible();
      await expect(page.locator(".mp-breadcrumb-row")).toHaveCount(0);
      await expect(page.getByRole("navigation", { name: "目录路径" })).toHaveCount(0);
    }

    // Drilling into a facet folder still shows the facet-rooted crumbs.
    await nav.getByRole("button", { name: "最近添加", exact: true }).click();
    await expect(page.getByRole("heading", { name: "最近添加", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "文件夹", exact: true }).click();
    const facetFolder = page.getByRole("option", { name: /夏日精选/ });
    await expect(facetFolder).toBeVisible();
    await facetFolder.dblclick();
    await expect(page.getByRole("heading", { name: "夏日精选", exact: true }).first()).toBeVisible();
    const facetCrumb = page.getByRole("navigation", { name: "目录路径" });
    await expect(facetCrumb).toBeVisible();
    await expect(facetCrumb.getByRole("button", { name: "最近添加", exact: true })).toBeEnabled();
    await expect(facetCrumb.locator('[aria-current="location"]')).toHaveText("夏日精选");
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
