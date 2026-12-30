import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";
import { confirmScrapeOptions, openLibraryImport } from "./helpers/library";
import { expectSingleOpenBar } from "./helpers/selectionBar";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r5");

test.beforeAll(() => {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
});

async function assertSelectionBarCenteredAndToastAbove(page: Page, expectToast: boolean, shotName?: string) {
  const bar = await expectSingleOpenBar(page);
  const col = page.locator(".mp-main-col");
  const [barBox, colBox] = await Promise.all([bar.boundingBox(), col.boundingBox()]);
  expect(barBox && colBox).toBeTruthy();
  const barCenter = barBox!.x + barBox!.width / 2;
  const colCenter = colBox!.x + colBox!.width / 2;
  expect(Math.abs(barCenter - colCenter)).toBeLessThanOrEqual(2);
  if (expectToast) {
    const toast = page.locator(".mp-toast").first();
    await expect(toast).toBeVisible();
    const toastBox = await toast.boundingBox();
    expect(toastBox).toBeTruthy();
    expect(toastBox!.y + toastBox!.height).toBeLessThanOrEqual(barBox!.y - 8);
  }
  if (shotName) {
    await page.screenshot({ path: path.join(SHOTS_DIR, shotName) });
  }
}

async function importAllLibraryWorks(page: Page, width: number, delayMs = 0) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&chrome=hidden&delayMs=${delayMs}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-wall button.mp-work-poster").first()).toBeVisible();
}

for (const width of [1440, 980] as const) {
  const height = width === 980 ? 720 : 900;

  test(`UI-11 SelectionActionBar centred and toast gap >= 8px across pages at ${width}x${height}`, async ({ page }) => {
    test.setTimeout(90_000);

    // 1) Files page (with toast from download)
    await open(page, width, height, "m5b");
    await signIn(page, 16);
    await page.getByRole("option").first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "下载到 PC" }).click();
    await page.getByRole("button", { name: "确认下载" }).click();
    await expect(page.locator(".mp-toast")).toBeVisible();
    await page.getByRole("option").first().click();
    await assertSelectionBarCenteredAndToastAbove(page, true);

    // 2) Pinned page
    await page.getByRole("option").nth(1).click({ button: "right" });
    await page.getByRole("menuitem", { name: "固定", exact: true }).click();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "已固定", exact: true }).click();
    const pinnedRegion = page.getByRole("region", { name: "已固定" });
    await expect(pinnedRegion.getByRole("option").first()).toBeVisible();
    await pinnedRegion.getByRole("option").first().click();
    await assertSelectionBarCenteredAndToastAbove(page, false);

    // 3) History page (with toast from deleting 1 row)
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=history-list&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation").getByRole("button", { name: "播放历史", exact: true }).click();
    const histRows = page.locator(".mp-history-row");
    await expect(histRows).toHaveCount(5);
    // The row's actions are hover-revealed (opacity 0 + pointer-events none until :hover).
    await histRows.first().hover();
    await histRows.first().getByRole("button", { name: /删除/ }).click();
    await page.getByRole("dialog").getByRole("button", { name: "删除记录" }).click();
    await expect(page.locator(".mp-toast")).toBeVisible();
    await histRows.first().click();
    await assertSelectionBarCenteredAndToastAbove(page, true);

    // 4) Library wall + bar/toast screenshot + Entity page
    await importAllLibraryWorks(page, width);
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().click();
    await (await expectSingleOpenBar(page)).getByRole("button", { name: "编辑标签…" }).click();
    const tagDialog = page.getByRole("dialog", { name: "编辑标签" });
    await tagDialog.getByRole("textbox").fill("界面检查");
    await tagDialog.getByRole("button", { name: "添加到全部" }).click();
    await expect(tagDialog.getByText("界面检查")).toBeVisible();
    await tagDialog.locator(".mp-dialog-footer").getByRole("button", { name: "关闭" }).click();
    await assertSelectionBarCenteredAndToastAbove(page, true, `library-bar-toast-${width}.png`);

    // Entity page
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "标签", exact: true }).click();
    await page.getByRole("option", { name: /界面检查/ }).first().dblclick();
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().click();
    await assertSelectionBarCenteredAndToastAbove(page, false);

    // 5) 片单 page (with toast from removing 1 item)
    await open(page, width, height, "m7b");
    await signIn(page, 16);
    // m7b starts without collections: create 演员 in the first picker, then add the second file.
    await page.getByRole("option").first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click();
    await page.getByRole("menuitem", { name: "选择片单…" }).click();
    const firstPicker = page.getByRole("dialog", { name: "加入片单" });
    await firstPicker.getByRole("textbox", { name: "新片单名称" }).fill("演员");
    await firstPicker.getByRole("button", { name: "新建片单" }).click();
    await expect(firstPicker.getByRole("checkbox", { name: "演员" })).toBeChecked();
    await firstPicker.getByRole("button", { name: "完成" }).click();
    await page.getByRole("option").nth(1).click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click();
    await page.getByRole("menuitem", { name: "选择片单…" }).click();
    const secondPicker = page.getByRole("dialog", { name: "加入片单" });
    await secondPicker.getByRole("checkbox", { name: "演员" }).check();
    await secondPicker.getByRole("button", { name: "完成" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
    await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "演员", exact: true }).click();
    if (width <= 1024) {
      const scrim = page.locator(".mp-collection-drawer-scrim");
      if (await scrim.count()) await scrim.click();
    }
    const listView = page.getByRole("button", { name: "列表视图" });
    if (await listView.count()) await listView.first().click();
    const colRows = page.getByRole("listbox", { name: "文件与文件夹列表" }).getByRole("option");
    await expect(colRows).toHaveCount(2);
    await colRows.first().click();
    await page.getByRole("button", { name: "移出片单" }).click();
    await expect(page.locator(".mp-toast")).toBeVisible();
    await colRows.first().click();
    await assertSelectionBarCenteredAndToastAbove(page, true);
  });

  test(`LC15 r5 library header and collections screenshots at ${width}x${height}`, async ({ page }) => {
    test.setTimeout(90_000);
    await importAllLibraryWorks(page, width);
    await expect(page.locator(".mp-lib-header")).toBeVisible();
    await expect(page.locator(".mp-lib-header .mp-selection-header")).toHaveCount(0);
    await expect(page.locator(".mp-work-poster-wall button.mp-work-poster").first()).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `library-header-empty-${width}.png`) });

    const posters = page.locator(".mp-work-poster-wall button.mp-work-poster");
    await posters.first().click();
    await expect(page.locator('.mp-lib-header .mp-selection-header [aria-label="已选 1 部"]')).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `library-header-one-${width}.png`) });

    // CONS-R5: Ctrl+A on the wall selects every loaded work (40 in the library fixture).
    await page.keyboard.press("Control+a");
    await expect(page.locator('.mp-lib-header .mp-selection-header [aria-label="已选 40 部"]')).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `library-header-40-${width}.png`) });

    await page.getByRole("button", { name: "取消选择", exact: true }).click();
    await expect(page.locator(".mp-lib-header .mp-selection-header")).toHaveCount(0);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    await confirmScrapeOptions(page);
    // SCT-7: a notice says the look-up began, or already that it ended; the header has no entry for it.
    await expect(page.getByText(/^(正在查找未刮削的作品$|查找完成 · )/)).toBeVisible();
    await expect(page.getByRole("button", { name: /获取中 \d+\/6|预览 6 部|写入未完成/ })).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOTS_DIR, `library-header-scrape-${width}.png`) });
    await page.keyboard.press("Escape");

    // 片单 nested tree + menu + 移动到… dialog
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
    const tree = page.getByRole("region", { name: "片单树" });
    await tree.getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill("主片单");
    await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    await tree.getByRole("treeitem", { name: "主片单" }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "新建子片单" }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill("二级片单");
    await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    await expect(tree.getByRole("treeitem", { name: "二级片单" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `collections-tree-${width}.png`) });

    await tree.getByRole("treeitem", { name: "二级片单" }).getByRole("button", { name: "二级片单", exact: true }).click({ button: "right" });
    await expect(page.getByRole("menu", { name: "片单操作" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `collections-menu-${width}.png`) });

    await page.getByRole("menuitem", { name: "移动到…" }).click();
    await expect(page.getByRole("dialog", { name: "移动到…" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `collections-move-${width}.png`) });
  });

  test(`LC15 r5 player, upload, archive, transfer, search screenshots at ${width}x${height}`, async ({ page }) => {
    test.setTimeout(90_000);

    // Player popovers
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/viewer.html?scenario=player-landscape-playing");
    await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();

    await page.getByRole("button", { name: /倍速/ }).click();
    await expect(page.getByRole("menu", { name: "倍速播放" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `player-speed-menu-${width}.png`) });

    await page.getByRole("button", { name: /画质/ }).click();
    await expect(page.getByRole("menu", { name: "清晰度" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `player-quality-menu-${width}.png`) });

    await page.getByRole("button", { name: "字幕", exact: true }).click();
    await expect(page.getByRole("radiogroup", { name: "字幕选择" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `player-subtitle-panel-${width}.png`) });

    await page.getByRole("button", { name: "静音", exact: true }).click();
    await page.getByRole("button", { name: "播放设置", exact: true }).click();
    await expect(page.getByRole("tabpanel", { name: "声音" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `player-muted-volume-${width}.png`) });

    // Upload confirm + upload transfer remove dialog. `uploadPending=1` keeps the synthetic
    // uploads running so the active upload queue has rows (the default fixture completes them).
    await page.goto("/?scenario=m5a-uploads&chrome=hidden&delayMs=0&uploadPending=1");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "上传", exact: true }).click();
    await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    const uploadDialog = page.getByRole("dialog", { name: "确认上传" });
    await expect(uploadDialog).toBeVisible();
    await expect(uploadDialog.getByText(/已选择 3 项/)).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `upload-confirm-dialog-${width}.png`) });
    await uploadDialog.getByRole("button", { name: /开始上传/ }).click();
    const uploadToast = page.locator(".mp-toast");
    await expect(uploadToast).toContainText("已加入上传队列 3 项");
    await uploadToast.getByRole("button", { name: "查看", exact: true }).click();
    const uploadRow = page.locator('.mp-task-list [role="option"]').first();
    await expect(uploadRow).toBeVisible();
    await expect(uploadRow).toContainText("上传中");
    await uploadRow.click();
    await (await expectSingleOpenBar(page)).getByRole("button", { name: "移除任务", exact: true }).click();
    const removeDialog = page.getByRole("dialog", { name: "移除上传任务？" });
    await expect(removeDialog).toBeVisible();
    // LC-31(b): the removal card names the upload direction, not 下载中.
    await expect(removeDialog.locator(".mp-delete-item-state").first()).toHaveText("上传中");
    await page.screenshot({ path: path.join(SHOTS_DIR, `transfer-remove-card-${width}.png`) });
    await removeDialog.getByRole("button", { name: "保留任务" }).click();
    await expect(removeDialog).toHaveCount(0);

    // Archive password dialog + archive list
    await page.goto("/?scenario=m5b&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("option", { name: /剪辑工程模板\.zip/ }).dblclick();
    await expect(page.getByRole("dialog", { name: "在线解压 · 需要密码" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `archive-password-dialog-${width}.png`) });
    await page.getByRole("dialog").getByRole("button", { name: "取消" }).click();
    await page.getByRole("button", { name: "返回文件", exact: true }).first().click();
    await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
    await expect(page.getByRole("list", { name: "压缩包条目列表" })).toBeVisible();
    await expect(page.getByRole("list", { name: "压缩包条目列表" }).getByRole("listitem").first()).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `archive-list-${width}.png`) });

    // Search history panel
    await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    // Submit two searches so the history panel shows real rows, then reopen it from the field.
    const searchField = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await searchField.fill("海边");
    await searchField.press("Enter");
    await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
    await searchField.fill("旅行");
    await searchField.press("Enter");
    await expect(page.getByRole("heading", { name: "“旅行” 的搜索结果" })).toBeVisible();
    await searchField.click();
    const searchDialog = page.getByRole("dialog", { name: "原位搜索" });
    await expect(searchDialog).toBeVisible();
    await expect(searchDialog.getByText("搜索历史")).toBeVisible();
    await expect(searchDialog.locator(".mp-search-history-row")).toHaveCount(2);
    await expect(searchDialog.getByRole("button", { name: "海边", exact: true })).toBeVisible();
    await expect(searchDialog.getByRole("button", { name: "旅行", exact: true })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `search-history-panel-${width}.png`) });
  });
}
