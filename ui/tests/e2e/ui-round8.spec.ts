import { expect, test, type Locator, type Page } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";
import { openM6, sharesNav } from "./m6-helpers";

async function signIn(page: Page, scenario: string, width = 1440, height = 900) {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function readDialogHeaderMetrics(panel: Locator) {
  return panel.evaluate((node) => {
    const header = node.querySelector<HTMLElement>(".mp-dialog-header");
    const title = header?.querySelector<HTMLElement>("h2");
    if (!header || !title) throw new Error("Missing .mp-dialog-header or h2");
    const headerRect = header.getBoundingClientRect();
    const headerStyle = getComputedStyle(header);
    const titleStyle = getComputedStyle(title);
    const panelClientWidth = node.clientWidth;
    return {
      headerHeight: headerRect.height,
      headerWidth: headerRect.width,
      panelClientWidth,
      titleFontSize: titleStyle.fontSize,
      titleFontWeight: titleStyle.fontWeight,
      borderBottomWidth: parseFloat(headerStyle.borderBottomWidth),
      borderBottomStyle: headerStyle.borderBottomStyle,
    };
  });
}

test("G1: external share page uses shared PageHeader and file-list row geometry", async ({ page }) => {
  await signIn(page, "m7a");
  const filesTitleSize = await page.locator(".mp-page-title").evaluate((node) => getComputedStyle(node).fontSize);

  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=share-external&chrome=hidden&delayMs=0");
  await expect(page.getByText("分享链接 · 预览，不会自动转存")).toBeVisible();

  const header = page.locator(".mp-external-share .mp-content-header");
  await expect(header.locator(".mp-page-title")).toHaveCSS("font-size", filesTitleSize);

  const alignment = await page.evaluate(() => {
    const titleRow = document.querySelector<HTMLElement>(".mp-external-share .mp-content-title-row")!.getBoundingClientRect();
    const save = document.querySelector<HTMLElement>(".mp-external-save")!.getBoundingClientRect();
    const panel = document.querySelector<HTMLElement>(".mp-external-items")!.getBoundingClientRect();
    const firstIcon = document.querySelector<HTMLElement>(".mp-external-items li:first-child svg")!.getBoundingClientRect();
    const expectedSaveTop = titleRow.top + (titleRow.height - save.height) / 2;
    return {
      saveTopDelta: Math.abs(save.top - expectedSaveTop),
      iconInsetLeft: firstIcon.left - panel.left,
    };
  });

  expect(alignment.saveTopDelta).toBeLessThanOrEqual(2);
  expect(alignment.iconInsetLeft).toBeGreaterThanOrEqual(12);
});

test("G2: shares table hides secondary columns at 980x700 without clipping 撤销分享, keeps full columns at 1440", async ({ page }) => {
  await openM6(page);
  await sharesNav(page).click();
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("columnheader", { name: "关注人数" })).toBeVisible();

  await page.setViewportSize({ width: 980, height: 700 });
  await expect(table.getByRole("columnheader", { name: "关注人数" })).toBeHidden();
  await expect(table.getByRole("columnheader", { name: "修改时间" })).toBeHidden();

  const wrap = page.locator(".mp-share-table-wrap");
  const overflow = await wrap.evaluate((node) => ({
    scrollWidth: node.scrollWidth,
    clientWidth: node.clientWidth,
  }));
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1);

  const revokeBtn = table.getByRole("button", { name: "撤销分享" }).first();
  await expect(revokeBtn).toBeVisible();
  const rects = await page.evaluate(() => {
    const wrapRect = document.querySelector<HTMLElement>(".mp-share-table-wrap")!.getBoundingClientRect();
    const btnRect = document.querySelector<HTMLElement>(".mp-share-table .mp-share-row-action")!.getBoundingClientRect();
    return { wrapLeft: wrapRect.left, wrapRight: wrapRect.right, btnLeft: btnRect.left, btnRight: btnRect.right };
  });
  expect(rects.btnLeft).toBeGreaterThanOrEqual(rects.wrapLeft - 1);
  expect(rects.btnRight).toBeLessThanOrEqual(rects.wrapRight + 1);
});

test("fx_dlg_1_details_escape_closes", async ({ page }) => {
  await openM4(page);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.getByRole("option").first().click();
  await page.getByRole("button", { name: "详细信息" }).click();
  const details = page.locator("dialog[data-dialog='file-detail']");
  await expect(details).toBeVisible();

  await page.keyboard.press("Escape");
  // The first 回收站 visit loads its lazy chunk, hiding and revealing the Files
  // subtree while the native dialog is still playing its exit.
  await trashNav(page).click();

  await expect(details).toHaveCount(0);
  await expect(page.getByRole("button", { name: "清空回收站" })).toBeEnabled();
});

test("G3: shared and native dialogs share 60px header, title scale, and full-bleed header separator", async ({ page }) => {
  const results: Array<{ name: string; metrics: Awaited<ReturnType<typeof readDialogHeaderMetrics>> }> = [];

  // 1. new-folder
  await openM4(page);
  await page.getByRole("button", { name: "新建文件夹" }).click();
  const newFolder = page.getByRole("dialog", { name: "新建文件夹" });
  await expect(newFolder).toBeVisible();
  results.push({ name: "new-folder", metrics: await readDialogHeaderMetrics(newFolder) });
  await page.keyboard.press("Escape");

  // 2. DriveDetails (native dialog)
  await page.getByRole("option").first().click();
  await page.getByRole("button", { name: "详细信息" }).click();
  const details = page.locator("dialog[data-dialog='file-detail']");
  await expect(details).toBeVisible();
  results.push({ name: "drive-details", metrics: await readDialogHeaderMetrics(details) });
  await page.keyboard.press("Escape");

  // 3. empty-trash confirm
  await trashNav(page).click();
  await page.getByRole("button", { name: "清空回收站" }).click();
  const emptyTrash = page.getByRole("dialog", { name: "清空回收站" });
  await expect(emptyTrash).toBeVisible();
  results.push({ name: "empty-trash", metrics: await readDialogHeaderMetrics(emptyTrash) });
  await page.keyboard.press("Escape");

  // 4. logout confirm
  await signIn(page, "m7b");
  await page.getByRole("button", { name: "账号" }).click();
  const account = page.getByRole("dialog", { name: "账号与安全" });
  await account.getByRole("button", { name: "退出当前账号" }).click();
  const logoutConfirm = page.getByRole("dialog", { name: "退出登录？" });
  await expect(logoutConfirm).toBeVisible();
  results.push({ name: "logout-confirm", metrics: await readDialogHeaderMetrics(logoutConfirm) });

  // 5. transfer delete
  await signIn(page, "transfer-mixed");
  await page.getByRole("button", { name: "传输", exact: true }).click();
  await page.getByRole("button", { name: "更多操作 拍摄清单.pdf" }).click();
  await page.getByRole("menuitem", { name: "删除", exact: true }).click();
  const transferDelete = page.locator("dialog.mp-dialog.mp-delete-dialog");
  await expect(transferDelete).toBeVisible();
  results.push({ name: "transfer-delete", metrics: await readDialogHeaderMetrics(transferDelete) });

  // 6. cloud create
  await signIn(page, "m5b");
  await page.getByRole("button", { name: "云下载", exact: true }).click();
  const cloudCreate = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
  await expect(cloudCreate).toBeVisible();
  results.push({ name: "cloud-create", metrics: await readDialogHeaderMetrics(cloudCreate) });

  const baseline = results[0]!.metrics;
  for (const { name, metrics } of results) {
    expect(Math.abs(metrics.headerHeight - baseline.headerHeight), `${name} headerHeight`).toBeLessThanOrEqual(1);
    expect(metrics.titleFontSize, `${name} titleFontSize`).toBe(baseline.titleFontSize);
    expect(metrics.borderBottomWidth, `${name} borderBottomWidth`).toBeGreaterThan(0);
    expect(metrics.borderBottomStyle, `${name} borderBottomStyle`).not.toBe("none");
    expect(Math.abs(metrics.headerWidth - metrics.panelClientWidth), `${name} full-bleed separator`).toBeLessThanOrEqual(1);
  }
});
