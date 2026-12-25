import { expect, test, type Page } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

async function signIn(page: Page, scenario: string) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function capture(page: Page, name: string) {
  const directory = process.env.UI_FIX_CAPTURE_DIR;
  if (!directory) return;
  await page.waitForTimeout(250);
  await page.screenshot({ path: `${directory}/${name}` });
}

// A lazy page chunk paints PageShell (the page title and nothing else) until it resolves —
// see first-paint.spec.ts (fp_no_suspense_blank_on_first_visit, fp_preloaded_page_renders_without_shell).
// Title-row geometry is only defined on the settled page, so gate on the shell being gone.
async function pageSettled(page: Page) {
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  // The shell mounts a tick after the nav click, so also wait for the real page's title-row controls.
  await expect(page.locator(".mp-content-title-row:visible button:visible").first()).toBeVisible();
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
}

async function selectFirstFile(page: Page) {
  const item = page.getByRole("option").first();
  await expect(item).toBeVisible();
  await item.click();
  const bar = page.locator(".mp-selection-bar[data-open='true']");
  await expect(bar).toBeVisible();
  return bar;
}

test("files and trash use the same rendered selection-bar geometry", async ({ page }) => {
  await signIn(page, "m7a");
  const fileBar = await selectFirstFile(page);
  const fileGeometry = await fileBar.evaluate((node) => {
    const style = getComputedStyle(node);
    const button = node.querySelector<HTMLElement>("button")!;
    const rect = node.getBoundingClientRect();
    const buttonRect = button.getBoundingClientRect();
    return { height: rect.height, radius: style.borderRadius, background: style.backgroundColor, button: [buttonRect.width, buttonRect.height] };
  });
  await capture(page, "r6-files-selected.png");

  await openM4(page);
  await trashNav(page).click();
  const trashBar = await selectFirstFile(page);
  const trashGeometry = await trashBar.evaluate((node) => {
    const style = getComputedStyle(node);
    const button = node.querySelector<HTMLElement>("button")!;
    const rect = node.getBoundingClientRect();
    const buttonRect = button.getBoundingClientRect();
    return { height: rect.height, radius: style.borderRadius, background: style.backgroundColor, button: [buttonRect.width, buttonRect.height] };
  });
  expect(Math.abs(fileGeometry.height - trashGeometry.height)).toBeLessThanOrEqual(1);
  expect(fileGeometry.radius).toBe(trashGeometry.radius);
  expect(fileGeometry.background).toBe(trashGeometry.background);
  expect(fileGeometry.button).toEqual(trashGeometry.button);
  expect(trashGeometry.button).toEqual([40, 40]);
  await capture(page, "r6-trash-selected.png");
});

test("page-title controls align at 32px and shares matches the files title scale", async ({ page }) => {
  const checks: { title: number; control: number; delta: number; expected: number }[] = [];
  await signIn(page, "m7a");
  for (const navLabel of ["全部文件", "最近添加"] as const) {
    await page.getByRole("navigation").getByRole("button", { name: navLabel, exact: true }).click();
    // UI-R62 A8: the Files/Recent title row lives in the shell's pinned row, not in the page header.
    const result = await page.locator("[data-testid='pinned-title-row']").evaluate((row) => {
      const title = row.querySelector<HTMLElement>(".mp-page-title")!.getBoundingClientRect();
      const control = row.querySelector<HTMLElement>(".mp-view-toggle")!.getBoundingClientRect();
      return { title: title.height, control: control.height, delta: Math.abs((title.top + title.height / 2) - (control.top + control.height / 2)), expected: 32 };
    });
    checks.push(result);
  }
  await capture(page, "r6-recent.png");
  await openM4(page);
  await trashNav(page).click();
  await pageSettled(page);
  checks.push(await page.getByRole("heading", { name: "回收站", exact: true }).locator("xpath=../..").evaluate((header) => {
    const title = header.querySelector<HTMLElement>(".mp-page-title")!.getBoundingClientRect();
    const control = header.querySelector<HTMLElement>(".mp-view-toggle")!.getBoundingClientRect();
    return { title: title.height, control: control.height, delta: Math.abs((title.top + title.height / 2) - (control.top + control.height / 2)), expected: 32 };
  }));
  await signIn(page, "m5a-uploads");
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await pageSettled(page);
  checks.push(await page.locator(".mp-transfers-page .mp-content-header").evaluate((header) => {
    const title = header.querySelector<HTMLElement>(".mp-page-title")!.getBoundingClientRect();
    const control = header.querySelector<HTMLElement>(".mp-transfer-scope")!.getBoundingClientRect();
    // CONS-R16 (2026-12-15): the toolbar segmented control is 36 px tall.
    return { title: title.height, control: control.height, delta: Math.abs((title.top + title.height / 2) - (control.top + control.height / 2)), expected: 36 };
  }));
  await capture(page, "r6-transfers.png");
  for (const check of checks) {
    expect(Math.abs(check.control - check.expected)).toBeLessThanOrEqual(1);
    expect(check.delta).toBeLessThanOrEqual(2);
  }

  await signIn(page, "share-lifecycle&shareMode=");
  const filesTitleSize = await page.locator(".mp-page-title").evaluate((node) => getComputedStyle(node).fontSize);
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.getByRole("table", { name: "分享列表" })).toBeVisible();
  await expect(page.locator(".mp-share-page-header .mp-page-title")).toHaveCSS("font-size", filesTitleSize);
  await capture(page, "r6-shares.png");
});

test("FB-1a recent and search headers omit item-count meta text", async ({ page }) => {
  await signIn(page, "m7a");
  await page.getByRole("navigation").getByRole("button", { name: "最近添加", exact: true }).click();
  const recent = page.locator(".mp-content-header");
  await expect(recent.locator(".mp-page-meta")).toHaveCount(0);

  const search = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await search.fill("海边");
  await search.press("Enter");
  const searchHeader = page.locator(".mp-search-results .mp-content-header");
  await expect(searchHeader.locator(".mp-page-meta")).toHaveCount(0);
  await capture(page, "r6-search.png");
});

test("sort menu leaves content unblurred and uses no fullscreen backdrop", async ({ page }) => {
  await signIn(page, "m7a");
  const main = page.locator("main");
  const before = await main.evaluate((node) => ({ filter: getComputedStyle(node).filter, backdropFilter: getComputedStyle(node).backdropFilter }));
  await page.getByRole("button", { name: "排序", exact: true }).click();
  await expect(page.locator(".mp-sort-popover")).toBeVisible();
  expect(await page.locator(".mp-backdrop-cutout").count()).toBe(0);
  expect(await main.evaluate((node) => ({ filter: getComputedStyle(node).filter, backdropFilter: getComputedStyle(node).backdropFilter }))).toEqual(before);
  await capture(page, "r6-sort-menu.png");
});

test("LIST context menu opened over a selection bar remains the topmost hit target", async ({ page }) => {
  await signIn(page, "m7a");
  const bar = await selectFirstFile(page);
  await page.getByRole("button", { name: "列表视图" }).click();
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  await list.evaluate((node) => node.scrollTop = node.scrollHeight);
  const selection = await bar.boundingBox();
  expect(selection).not.toBeNull();
  // Choose a visible row near the bar; the submenu overlap is staged below after it opens.
  const options = page.getByRole("option");
  // The compact context menu is positioned from the pointer and viewport-clamped.
  // Aim near the selection bar so the rendered menu (including its current submenu)
  // actually straddles the bar instead of relying on the old fixed menu-height offset.
  const targetY = selection!.y - 100;
  const targetIndex = await options.evaluateAll((nodes, y) => nodes.reduce((closest, node, index) => {
    const rect = node.getBoundingClientRect();
    return Math.abs(rect.top + rect.height / 2 - y) < closest.distance
      ? { index, distance: Math.abs(rect.top + rect.height / 2 - y) } : closest;
  }, { index: 0, distance: Infinity }).index, targetY);
  const row = options.nth(targetIndex);
  const rowBox = (await row.boundingBox())!;
  await row.click({ button: "right", position: { x: selection!.x + selection!.width / 2 - 40 - rowBox.x, y: rowBox.height / 2 } });
  // COL-4-R2: the recent-collections submenu reuses the context-menu surface, so target the parent menu by label.
  const menu = page.locator('.mp-context-menu[aria-label="条目操作"]');
  await expect(menu).toBeVisible();
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  const submenu = page.getByRole("menu", { name: "最近使用的片单" });
  await expect(submenu.getByRole("menuitem", { name: "选择片单…" })).toBeVisible();
  // While a second click may come the bar is no hit target at all (UI-54), and the check would prove nothing.
  await expect(page.locator(":root[data-second-click]")).toHaveCount(0);
  const result = await submenu.evaluate((node) => {
    const submenu = node as HTMLElement;
    const bar = document.querySelector<HTMLElement>(".mp-selection-bar[data-open='true']")!.getBoundingClientRect();
    // Stage the submenu over the fixed selection bar to verify stacked-surface hit testing
    // independently of the changing menu-height and pointer-position geometry.
    submenu.style.top = `${bar.top + (bar.height - submenu.offsetHeight) / 2}px`; // LC-43: fixed, in the window
    const item = submenu.querySelector<HTMLElement>("button:last-child")!;
    const rect = item.getBoundingClientRect();
    const x = (Math.max(rect.left, bar.left) + Math.min(rect.right, bar.right)) / 2;
    const y = rect.top + rect.height / 2;
    const top = document.elementFromPoint(x, y);
    return {
      overlapsBar: rect.bottom > bar.top && rect.top < bar.bottom && rect.right > bar.left && rect.left < bar.right,
      isTopmost: top !== null && submenu.contains(top),
    };
  });
  expect(result.overlapsBar).toBe(true);
  expect(result.isTopmost).toBe(true);
  await capture(page, "r6-context-menu.png");
});

test("trash row action pills appear only after hover", async ({ page }) => {
  await openM4(page);
  await trashNav(page).click();
  const row = page.getByRole("option").first();
  const actions = row.locator(".mp-file-row-actions");
  await expect(actions).toHaveCSS("opacity", "0");
  await row.hover();
  await expect(actions).toHaveCSS("opacity", "1");
  await capture(page, "r6-trash-hover.png");
});

test("account and cloud dialogs share rendered header metrics", async ({ page }) => {
  await signIn(page, "m7b");
  const pageErrors: Error[] = [];
  page.on("pageerror", (error) => pageErrors.push(error));
  await page.getByRole("button", { name: /账号与存储空间/ }).click();
  const account = page.getByRole("dialog", { name: "账号与安全" });
  await expect(account).toBeVisible();
  expect(pageErrors).toEqual([]);
  const accountHeader = await account.locator(".mp-dialog-header").evaluate((node) => ({ height: node.getBoundingClientRect().height, title: getComputedStyle(node.querySelector("h2")!).fontSize }));
  await account.getByRole("button", { name: "关闭" }).click();
  await signIn(page, "m5b");
  await page.getByRole("button", { name: "云下载", exact: true }).click();
  const cloud = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
  await expect(cloud).toBeVisible();
  const cloudHeader = await cloud.locator(".mp-dialog-header").evaluate((node) => ({ height: node.getBoundingClientRect().height, title: getComputedStyle(node.querySelector("h2")!).fontSize }));
  expect(Math.abs(accountHeader.height - cloudHeader.height)).toBeLessThanOrEqual(1);
  expect(accountHeader.title).toBe(cloudHeader.title);
  await capture(page, "r6-cloud-dialog.png");
});

test("toast center x aligns with main column and selection bar at 1440 and 980 px", async ({ page }) => {
  await openM4(page);
  for (const width of [1440, 980] as const) {
    await page.setViewportSize({ width, height: 900 });
    const item = page.getByRole("option").first();
    await expect(item).toBeVisible();
    await item.click();
    const bar = page.locator(".mp-selection-bar[data-open='true']");
    await expect(bar).toBeVisible();
    await bar.evaluate(async (node) => {
      await Promise.all(node.getAnimations().map((animation) => animation.finished));
    });
    const barBox = (await bar.boundingBox())!;
    const mainColBox = (await page.locator(".mp-main-col").boundingBox())!;
    await item.press("Delete");
    const toast = page.locator(".mp-toast");
    await expect(toast).toBeVisible();
    const toastBox = (await toast.boundingBox())!;
    const toastCenterX = toastBox.x + toastBox.width / 2;
    const mainColCenterX = mainColBox.x + mainColBox.width / 2;
    const barCenterX = barBox.x + barBox.width / 2;
    expect(Math.abs(toastCenterX - mainColCenterX)).toBeLessThanOrEqual(2);
    expect(Math.abs(toastCenterX - barCenterX)).toBeLessThanOrEqual(2);
  }
});
