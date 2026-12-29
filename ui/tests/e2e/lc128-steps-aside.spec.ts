import { expect, test } from "@playwright/test";
import { openM4 } from "./m4-helpers";

for (const width of [1440, 980]) {
  const height = width <= 1120 ? 720 : 900;

  test(`LC-128 R2 refused name steps aside and reopens with suggestion at ${width}px`, async ({ page }, testInfo) => {
    await openM4(page, "m4-writes", "&writeDelayMs=1000");
    await page.setViewportSize({ width, height });
    await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "新建文件夹" });
    await dialog.getByRole("textbox").fill("旅行照片");
    await dialog.getByRole("button", { name: "创建" }).click();

    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("option", { name: /旅行照片/ }).and(page.locator('[data-entry-id^="pending:"]'))).toBeVisible();

    await expect(dialog).toBeVisible({ timeout: 3000 });
    await expect(dialog.getByText("此文件夹中已有同名文件夹。")).toBeVisible();
    await expect(dialog.getByRole("button", { name: "改用建议名称：旅行照片(1)" })).toBeVisible();
    await expect(dialog.getByRole("textbox")).toHaveValue("旅行照片");
    await page.screenshot({ path: testInfo.outputPath(`lc128-r2-conflict-reopen-${width}.png`) });
  });

  test(`LC-128 R2 folder left before refusal publishes lasting notice at ${width}px`, async ({ page }, testInfo) => {
    await openM4(page, "m4-writes", "&writeDelayMs=1200");
    await page.setViewportSize({ width, height });
    await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "新建文件夹" });
    await dialog.getByRole("textbox").fill("旅行照片");
    await dialog.getByRole("button", { name: "创建" }).click();
    await expect(dialog).toHaveCount(0);

    const existingFolder = page.getByRole("option", { name: /旅行照片/ }).and(page.locator(':not([data-entry-id^="pending:"])')).first();
    await existingFolder.dblclick();

    const notice = page.getByText("此文件夹中已有同名文件夹。");
    await expect(notice).toBeVisible({ timeout: 3000 });
    await expect(dialog).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`lc128-r2-left-folder-notice-${width}.png`) });

    await page.getByRole("button", { name: "查看", exact: true }).click();
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("button", { name: "改用建议名称：旅行照片(1)" })).toBeVisible();
  });

  test(`LC-128 R5 collection trash closes dialog and hides item immediately at ${width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0&writeDelayMs=1000");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();

    if (width <= 1024) {
      const showTree = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" });
      if (await showTree.isVisible()) await showTree.click();
    }
    const tree = page.getByRole("region", { name: "片单树" });
    await tree.getByRole("button", { name: "新建片单", exact: true }).click();
    const input = page.getByRole("textbox", { name: "片单名称" });
    await input.fill("测试片单");
    await input.press("Enter");
    await expect(tree.getByRole("button", { name: "测试片单", exact: true })).toBeVisible();

    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const fileItem = page.getByRole("option").first();
    await expect(fileItem).toBeVisible();
    const rowName = (await fileItem.innerText()).split("\n")[0]!.trim();
    await fileItem.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click();
    await page.getByRole("menuitem", { name: "选择片单…" }).click();
    await page.getByRole("checkbox", { name: "测试片单" }).check();
    await page.getByRole("button", { name: "完成" }).click();

    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) {
      const showTree = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" });
      if (await showTree.isVisible()) await showTree.click();
    }
    await tree.getByRole("button", { name: "测试片单", exact: true }).click();

    const firstRow = page.getByRole("option", { name: new RegExp(rowName) }).first();
    await expect(firstRow).toBeVisible();
    await firstRow.click();

    const trashButton = page.getByRole("button", { name: "移到回收站" }).first();
    await expect(trashButton).toBeVisible();
    await trashButton.click();

    const confirmDialog = page.locator(".mp-confirm-dialog");
    await expect(confirmDialog).toBeVisible();
    await confirmDialog.locator("button[data-dialog-confirm]").click();

    await expect(confirmDialog).toHaveCount(0);
    await expect(page.getByRole("option", { name: new RegExp(rowName) })).toHaveCount(0);
    // OU-2: head count, tree count, empty state and selection bar all match what is shown.
    await expect(page.locator(".mp-cinema-meta")).toHaveText("0 项");
    await expect(tree.locator(".mp-collection-count")).toHaveCount(0);
    await expect(page.getByText("这个片单还是空的")).toBeVisible();
    await expect(page.locator('.mp-selection-bar[data-open="true"]')).toHaveCount(0);
    for (const bar of await page.locator(".mp-selection-bar").all()) {
      await expect(bar).toHaveCSS("opacity", "0");
    }
    await page.screenshot({ path: testInfo.outputPath(`lc128-r5-collection-trash-${width}.png`) });
  });
}
