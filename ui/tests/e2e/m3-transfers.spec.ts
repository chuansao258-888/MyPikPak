import { expect, test, type Locator, type Page } from "@playwright/test";
import { expectDialogCentred } from "./helpers/dialog";

async function signIn(page: Page, scenario = "normal", width = 1440) {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`ux_04 transfers selection capsule sits in the filter row with a select-all switch at ${width}px`, async ({ page }) => {
    await signIn(page, "transfer-missing-file", width);
    await page.getByRole("option", { name: /海边日记.mp4/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "下载到 PC" }).click();
    await page.getByRole("button", { name: "确认下载" }).click();
    await openEnqueuedDownload(page);
    const task = page.getByRole("option", { name: /海边日记.mp4/ });
    await expect(task).toBeVisible();
    await task.click();
    const bar = page.locator(".mp-selection-bar[data-open='true']");
    const summary = page.locator(".mp-transfers-filter-row .mp-selection-header");
    await expect(summary.getByLabel("已选 1 项")).toBeVisible();
    const selectAll = summary.getByRole("switch", { name: "取消全选" });
    await expect(selectAll).toHaveAttribute("aria-checked", "true");
    await expect(page.locator(".mp-content-title-row .mp-selection-header")).toHaveCount(0);
    await expect(bar.getByLabel("已选 1 项")).toHaveCount(0);
    await expect(bar.locator("button:not(.mp-icon-button)")).toHaveCount(0);
    await selectAll.click();
    await expect(page.locator(".mp-selection-header")).toHaveCount(0);
  });
}

// E2E-BASE K04/K05 ruling: enqueue stays on the current page until 查看.
async function openEnqueuedDownload(page: Page) {
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const notice = page.locator(".mp-toast");
  await expect(notice).toContainText("已加入下载队列");
  const view = notice.getByRole("button", { name: "查看", exact: true });
  await expect(view).toBeVisible();
  await view.click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
}

async function openRemoveMenu(page: Page, row: Locator) {
  await row.hover();
  await row.getByRole("button", { name: /更多操作/ }).click();
  await page.getByRole("menuitem", { name: "删除", exact: true }).click();
}

test("select, choose a destination, pause, resume, and remove the completed record", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signIn(page);
  await page.getByRole("option", { name: /海边日记.mp4/ }).click();
  const trigger = page.getByRole("button", { name: "下载到 PC" });
  await trigger.focus();
  await trigger.press("Enter");
  const dialog = page.getByRole("dialog", { name: "下载到 PC" });
  await expectDialogCentred(page, dialog);
  await expect(dialog.getByRole("status")).toHaveText("下载");
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
  await expect(dialog).toHaveCount(0);
  await trigger.click();
  await dialog.getByRole("button", { name: "更改" }).click();
  await expect(dialog.getByRole("status")).toHaveText("桌面");
  await dialog.getByRole("button", { name: "确认下载" }).click();
  await openEnqueuedDownload(page);
  const row = page.locator(".mp-task-row").filter({ hasText: "海边日记.mp4" });
  await row.hover();
  await row.getByRole("button", { name: /暂停/ }).click();
  await expect(row).toHaveAttribute("data-state", "paused");
  await row.getByRole("button", { name: /继续/ }).click();
  await page.getByRole("button", { name: "已完成", exact: true }).click();
  await expect(row).toHaveAttribute("data-state", "completed");
  await openRemoveMenu(page, row);
  const removal = page.getByRole("dialog", { name: "移除下载记录" });
  await expectDialogCentred(page, removal);
  await expect(removal.getByRole("checkbox")).not.toBeChecked();
  await removal.getByRole("button", { name: "仅移除记录" }).click();
  await expect(page.getByText("暂无已完成的下载")).toBeVisible();
  await page.getByRole("button", { name: "未完成", exact: true }).click();
  await expect(page.getByText("暂无未完成下载")).toBeVisible();
  await page.getByRole("button", { name: "回到云盘" }).click();
  await expect(trigger).toHaveCount(0);
});

test("cancel active downloads and report a missing local file", async ({ page }) => {
  await signIn(page, "transfer-missing-file");
  await page.getByRole("option", { name: /海边日记.mp4/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "下载到 PC" }).click();
  await page.getByRole("button", { name: "确认下载" }).click();
  await openEnqueuedDownload(page);
  const row = page.locator(".mp-task-row").filter({ hasText: "海边日记.mp4" });
  await openRemoveMenu(page, row);
  await page.getByRole("button", { name: "取消这项下载" }).click();
  await expect(page.getByText("暂无未完成下载")).toBeVisible();
  await page.getByRole("button", { name: "回到云盘" }).click();
  await page.getByRole("option", { name: /海边日记.mp4/ }).click();
  await page.getByRole("button", { name: "下载到 PC" }).click();
  await page.getByRole("button", { name: "确认下载" }).click();
  await openEnqueuedDownload(page);
  await page.getByRole("button", { name: "已完成", exact: true }).click();
  await row.hover();
  await row.getByRole("button", { name: /在资源管理器中显示/ }).click();
  await expect(page.getByText(/已被移走或替换/)).toBeVisible();
  await openRemoveMenu(page, row);
  await page.getByRole("checkbox", { name: "同时删除本地文件" }).check();
  await page.getByRole("button", { name: "移除记录与文件" }).click();
  await expect(page.getByText(/以下本地文件已不存在/)).toBeVisible();
});
