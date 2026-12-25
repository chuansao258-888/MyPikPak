import { expect, test, type Locator, type Page } from "@playwright/test";

async function browse(page: Page, scenario = "pagination", width = 1100, height = 390) {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0&driveTest=1`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

function appended(page: Page) {
  return page.evaluate(() => window.previewDriveTest!.calls.filter((input) => input.cursor != null).length);
}

test("UX-04-R2 Files selection actions also appear in the context menu at wide and compact widths", async ({ page }) => {
  for (const viewport of [{ width: 1440, height: 900 }, { width: 980, height: 700 }]) {
    await page.setViewportSize(viewport);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    const first = page.getByRole("listbox", { name: "文件与文件夹列表" }).getByRole("option").first();
    await first.click();
    const bar = page.locator(".mp-selection-bar[data-open='true']");
    const actionNames = await bar.locator("button").evaluateAll((buttons) => buttons.map((button) =>
      button.getAttribute("aria-label") ?? button.getAttribute("title")));
    await first.click({ button: "right" });
    const menu = page.getByRole("menu", { name: "条目操作" });
    const menuNames = (await menu.getByRole("menuitem").allTextContents()).map((name) => name.trim());
    expect(menuNames).toEqual(expect.arrayContaining(actionNames));
    await page.keyboard.press("Escape");
    await page.goto("about:blank");
  }
});

test("DRV-R1 streams continuation with one in-flight request even with simultaneous scrolling and End", async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 390 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=pagination&chrome=hidden&delayMs=0&driveTest=1");
  await page.evaluate(() => window.previewDriveTest!.hold());
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  const options = page.getByRole("option");
  await expect(options.first()).toBeVisible();
  await expect(options).toHaveCount(8);
  await expect.poll(() => appended(page)).toBe(1);
  await expect(page.getByText("正在加载下一页…")).toHaveCount(0);
  const scroll = page.getByTestId("content-scroll");
  expect(await scroll.evaluate((node) => node.scrollHeight - node.scrollTop - node.clientHeight)).toBeGreaterThan(
    await scroll.evaluate((node) => node.clientHeight),
  );
  await options.nth(4).evaluate((elt) => (elt as HTMLElement).focus({ preventScroll: true }));
  await page.keyboard.press("End");
  await expect(options.last()).toBeFocused();
  await scroll.evaluate((node) => { node.scrollTop = node.scrollHeight; node.dispatchEvent(new Event("scroll")); });
  const focusedId = await page.evaluate(() => document.activeElement?.getAttribute("data-entry-id"));
  expect(focusedId).toBeTruthy();
  expect(await appended(page)).toBe(1);
  await page.evaluate(() => window.previewDriveTest!.release());
  await expect(options.last()).toHaveAttribute("aria-setsize", "16"); // THC-B03 overscan 2: not every loaded row is in the DOM
  await expect(page.locator(`[role="option"][data-entry-id="${focusedId}"]`)).toBeFocused();
  await expect(page.locator("[aria-live=polite]").filter({ hasText: "已加载 16 项" })).toHaveCount(1);
  await expect(page.getByText("已显示全部条目")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "加载更多" })).toHaveCount(0);
  await page.keyboard.press("End");
  expect(await appended(page)).toBe(1);
});

test("scroll triggers an append, an error pauses automatic loading, and the same cursor can be retried", async ({ page }) => {
  await browse(page, "append-fail-once");
  const scroll = page.getByTestId("content-scroll");
  await scroll.evaluate((node) => { node.scrollTop = node.scrollHeight; });
  const retry = page.getByRole("button", { name: "重试下一页" });
  await expect(retry).toBeVisible();
  const options = page.getByRole("option");
  await expect(options).toHaveCount(8);
  await options.last().press("End");
  expect(await appended(page)).toBe(1);
  await retry.click();
  await expect(options.last()).toHaveAttribute("aria-setsize", "16"); // THC-B03 overscan 2: not every loaded row is in the DOM
  const cursors = await page.evaluate(() => window.previewDriveTest!.calls.flatMap((input) => input.cursor ? [input.cursor] : []));
  expect(cursors).toEqual(["8", "8"]);
});

test("End reaches the final item, an evicted continuation keeps focus, and reload starts without a cursor", async ({ page }) => {
  await browse(page, "pagination-evicted");
  const options = page.getByRole("option");
  await expect(page.getByRole("button", { name: "重新载入首屏" })).toBeVisible();
  await options.first().evaluate((elt) => (elt as HTMLElement).focus({ preventScroll: true }));
  await page.keyboard.press("End");
  await expect(options.last()).toBeFocused();
  await expect(options).toHaveCount(8);
  await expect(page.getByRole("button", { name: "重试下一页" })).toHaveCount(0);
  expect(await appended(page)).toBe(1);
  await page.getByRole("button", { name: "重新载入首屏" }).click();
  await expect.poll(() => appended(page)).toBeGreaterThanOrEqual(2);
  const calls = await page.evaluate(() => window.previewDriveTest!.calls);
  expect(calls.slice(0, 3).map((input) => input.cursor)).toEqual([undefined, "8", undefined]);
});

test("query change fences a pending append, and details retry and ancestor navigation use the same view", async ({ page }) => {
  await browse(page, "details-fail-once");
  await page.evaluate(() => window.previewDriveTest!.hold());
  await page.getByRole("option").first().press("End");
  await expect.poll(() => appended(page)).toBe(1);
  await page.getByRole("button", { name: "视频", exact: true }).click();
  await expect(page.getByRole("option")).toHaveCount(2);
  await page.evaluate(() => window.previewDriveTest!.release());
  await page.getByRole("button", { name: "文件夹", exact: true }).click();
  await expect(page.getByRole("option")).toHaveCount(5);
  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeVisible();
  await expect(page.getByRole("button", { name: "文件", exact: true })).toBeVisible();
  const tile = page.getByRole("option", { name: /灯塔远眺/ });
  await tile.press("Shift+F10");
  await page.getByRole("menuitem", { name: "详细信息" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText(/读取详细信息失败/)).toBeVisible();
  await dialog.getByRole("button", { name: "重试" }).click();
  await expect(dialog.getByText("灯塔远眺.mp4")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tile).toBeFocused();
  await tile.press("Shift+F10");
  await page.getByRole("menuitem", { name: "详细信息" }).click();
  // R58-C: the details dialog shows a 文件位置 link labelled with the parent folder name
  // (旅行照片); clicking it opens that folder and focus lands on its own heading.
  await dialog.getByRole("button", { name: "旅行照片" }).click();
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeFocused();
});

async function box(locator: Locator, expected: [number, number, number, number], tolerance = 2) {
  const observed = await locator.boundingBox();
  expect(observed).not.toBeNull();
  const actual = [observed!.x, observed!.y, observed!.width, observed!.height];
  for (const [index, target] of expected.entries()) {
    expect(Math.abs(actual[index]! - target), `expected ${expected.join(", ")}, received ${actual.join(", ")}`).toBeLessThanOrEqual(tolerance);
  }
}

async function selectionBox(page: Page) {
  const bar = page.locator(".mp-selection-bar[data-open='true']");
  await bar.evaluate(async (element) => {
    await Promise.all(element.getAnimations().map((animation) => animation.finished));
  });
  const observed = await bar.boundingBox();
  expect(observed).not.toBeNull();
  expect(Math.abs(observed!.height - 56)).toBeLessThanOrEqual(2);
  expect(observed!.width).toBeGreaterThanOrEqual(60);
  expect(Math.abs(observed!.y + observed!.height - (await page.evaluate(() => window.innerHeight - 40)))).toBeLessThanOrEqual(2);
}

test("Wide sorting and detail overlays and trimmed actions follow the adopted bounds", async ({ page }) => {
  await browse(page, "normal", 1440, 900);
  await expect(page.locator(".mp-login-toast")).toHaveCount(0);
  await page.getByRole("button", { name: "排序", exact: true }).click();
  const sortMenu = page.locator(".mp-sort-popover");
  await expect(sortMenu).toBeVisible();
  await expect(sortMenu).toHaveCSS("width", "248px");
  // R59-D adds the 文件夹置顶 toggle row to the sort menu: 266 -> 304 px; the menu now
  // carries multiple toggles, so the size contract is checked on the first one.
  // DSP-B05 removes the 应用到所有文件夹 row (moved to 设置): 304 -> 266 px.
  // LUR2-13 gives the sort heading its approved padding: 266 -> 276 px.
  await expect(sortMenu).toHaveCSS("height", "276px");
  await expect(sortMenu.locator(".mp-toggle").first()).toHaveCSS("width", "40px");
  await expect(sortMenu.locator(".mp-toggle").first()).toHaveCSS("height", "24px");
  // U5: menus are local surfaces and must not dim or blur the workspace.
  await expect(page.locator(".mp-backdrop-cutout")).toHaveCount(0);
  // UXC-B: without the root location row the filter chips and grid start 20 px higher.
  // CONS-R16 (2026-12-15): content-width chip, 12 px inline padding.
  await box(page.locator(".mp-filter-chip").first(), [278, 133, 50, 30]);
  await box(page.getByRole("option").first(), [278, 175, 264, 192]);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "排序", exact: true })).toBeFocused();
  const folder = page.getByRole("option", { name: /旅行照片/ });
  await page.mouse.click(580, 280, { button: "right" });
  const contextMenu = page.locator('.mp-context-menu[aria-label="条目操作"]');
  await expect(contextMenu).toBeVisible();
  const contextMenuBox = await contextMenu.boundingBox();
  expect(contextMenuBox).not.toBeNull();
  expect(Math.abs(contextMenuBox!.width - 222.4)).toBeLessThanOrEqual(1);
  // UX-05: action groups keep the adopted order and separators.
  // LIB-B01: folders also offer 「导入到影库」 next to 「加入片单」.
  await expect(page.getByRole("menuitem")).toHaveCount(6);
  await expect(page.getByRole("menuitem").allTextContents()).resolves.toEqual(["打开", "详细信息", "固定", "加入片单", "导入到影库", "下载到 PC"]);
  await expect(contextMenu.locator(":scope > [role=separator]")).toHaveCount(2);
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  await expect(page.getByRole("menu", { name: "最近使用的片单" }).getByRole("menuitem", { name: "选择片单…" })).toBeVisible();
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "固定" })).toBeVisible();
  await page.keyboard.press("Escape");
  await folder.click();
  await selectionBox(page);
  await page.getByRole("button", { name: "详细信息" }).click();
  // UI-R70 (c7a711ec) + UI-R70e (05224d90) changed this dialog's height on purpose: the metadata row
  // template renders as soon as the local entry is known (R70) and the preview tile now fits its
  // content (R70e), so the fit-content folder dialog settles at 460 x 456.3 instead of 441.8.
  // Centred in 1440x900: x = (1440-460)/2 = 490, y = (900-456.3)/2 = 221.9. Verified centred,
  // unclipped and fully inside the viewport in .shots/probe-details-1440.png.
  // Pending skeleton value cells make the dialog ~12px shorter, so measure only after they resolve.
  const detailsDialog = page.getByRole("dialog");
  await expect(detailsDialog.locator(".mp-detail-skeleton")).toHaveCount(0);
  await box(detailsDialog, [490, 221.9, 460, 456.3]);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "详细信息", exact: true })).toBeFocused();
  await page.getByRole("option").first().click({ modifiers: ["Control"] });
  await expect(page.locator('.mp-shell > .mp-selection-bar[data-open="true"]').getByRole("button", { name: "下载到 PC" })).toBeVisible();
  await expect(page.locator('.mp-shell > .mp-selection-bar[data-open="true"]').getByRole("button", { name: "加入片单" })).toBeVisible();
  await expect(page.locator('.mp-shell > .mp-selection-bar[data-open="true"]').getByRole("button", { name: "详细信息" })).toHaveCount(0);
  await expect(page.locator('.mp-shell > .mp-selection-bar[data-open="true"] button:not(.mp-icon-button)')).toHaveCount(0);
  await expect(page.locator(".mp-selection-header").getByLabel("已选 2 项")).toBeVisible();
  await expect(page.locator(".mp-selection-header").getByRole("button", { name: "取消选择" })).toBeVisible();
  await folder.click({ button: "right" });
  await expect(page.getByRole("menuitem")).toHaveCount(3);
  await expect(page.getByRole("menuitem").allTextContents()).resolves.toEqual(["固定", "加入片单", "下载到 PC"]);
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  await expect(page.getByRole("menu", { name: "最近使用的片单" }).getByRole("menuitem", { name: "选择片单…" })).toBeVisible();
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "固定" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "下载到 PC" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "详细信息" })).toHaveCount(0);
});

test("Compact exposes sort on the title row and uses the shared detail and selection sizes", async ({ page }) => {
  await browse(page, "normal", 980, 700);
  // UXC-E: no visible login toast.
  await expect(page.locator(".mp-login-toast")).toHaveCount(0);
  // UXC-A: sort is one click away on the title row, immediately before the view toggle.
  const sort = page.getByRole("button", { name: "排序", exact: true });
  await sort.click();
  // R59-D folders-first toggle row: 266 -> 304 px (DSP-B05: 304 -> 266 px); LUR2-13 heading padding: 266 -> 276 px.
  // SEL-R2 (2026-12-13): the 56 px 全选 button + 12 px gap moved the sort trigger, and its popover, 68 px left.
  await box(page.locator(".mp-sort-popover"), [520, 125, 248, 276]);
  // CONS-R16 (2026-12-15): content-width chip, 12 px inline padding.
  await box(page.locator(".mp-filter-chip").first(), [76, 140, 50, 30]);
  await page.keyboard.press("Escape");
  await expect(sort).toBeFocused();
  const file = page.getByRole("option").first();
  await file.click();
  const selectionBar = page.locator(".mp-selection-bar[data-open='true']");
  await expect(selectionBar).toBeVisible();
  await expect(selectionBar.locator("button:not(.mp-icon-button)")).toHaveCount(0);
  await expect(selectionBar.getByRole("button", { name: "加入片单" })).toBeVisible();
  await expect(page.locator(".mp-selection-header").getByLabel("已选 1 项")).toBeVisible();
  expect(await selectionBar.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
  await page.getByRole("button", { name: "取消选择" }).click();
  await file.click({ button: "right", position: { x: 16, y: 18 } });
  // UX-05: the compact context menu retains the same action order.
  await expect(page.getByRole("menuitem")).toHaveCount(4);
  await expect(page.getByRole("menuitem").allTextContents()).resolves.toEqual(["详细信息", "固定", "加入片单", "下载到 PC"]);
  const filesBarNames = await selectionBar.locator("button").evaluateAll((buttons) =>
    buttons.map((button) => button.getAttribute("aria-label") ?? button.getAttribute("title")));
  const filesMenuNames = await page.getByRole("menuitem").allTextContents();
  expect(filesMenuNames).toEqual(expect.arrayContaining(filesBarNames));
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  await expect(page.getByRole("menu", { name: "最近使用的片单" }).getByRole("menuitem", { name: "选择片单…" })).toBeVisible();
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "固定" })).toBeVisible();
  const menu = await page.locator('.mp-context-menu[aria-label="条目操作"]').boundingBox();
  // The two visible action groups are separated (download vs. destructive trash).
  expect(Math.abs(menu!.height - 170.4)).toBeLessThanOrEqual(2);
  await page.keyboard.press("Escape");
  await file.click();
  await selectionBox(page);
  await page.getByRole("button", { name: "详细信息" }).click();
  // Same UI-R70 / UI-R70e dialog at 980x700: x = (980-460)/2 = 260 and the settled 444.1px height
  // centers at y = (700-444.1)/2 = 128.0 (the file's detail set differs from the folder's, so this
  // content-sized dialog is 12.2px shorter than the wide case). Verified centred, unclipped and
  // fully inside the viewport in .shots/probe-details-980.png.
  const detailsDialog = page.getByRole("dialog");
  await expect(detailsDialog.locator(".mp-detail-skeleton")).toHaveCount(0);
  await box(detailsDialog, [260, 128.0, 460, 444.1]);
});

test("BRW-B11: title-row 32x32 back button appears left of title and vertically centred only inside subfolders", async ({ page }) => {
  await browse(page, "normal");
  const backBtn = page.locator(".mp-files-back-btn");
  await expect(backBtn).toHaveCount(0);

  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  const heading = page.getByRole("heading", { name: "旅行照片", exact: true });
  await expect(heading).toBeVisible();
  await expect(backBtn).toBeVisible();

  const btnBox = await backBtn.boundingBox();
  const titleBox = await heading.boundingBox();
  expect(btnBox).not.toBeNull();
  expect(titleBox).not.toBeNull();
  expect(Math.round(btnBox!.width)).toBe(32);
  expect(Math.round(btnBox!.height)).toBe(32);
  expect(btnBox!.x + btnBox!.width).toBeLessThanOrEqual(titleBox!.x + 1);
  const btnCenterY = btnBox!.y + btnBox!.height / 2;
  const titleCenterY = titleBox!.y + titleBox!.height / 2;
  expect(Math.abs(btnCenterY - titleCenterY)).toBeLessThanOrEqual(2);

  await backBtn.click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(backBtn).toHaveCount(0);
});

