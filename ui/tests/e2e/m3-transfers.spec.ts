import { expect, test, type Locator, type Page } from "@playwright/test";
import { expectDialogCentred } from "./helpers/dialog";

async function signIn(page: Page, scenario = "normal", width = 1440) {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`ux_04 transfers keeps page actions with the title-row delete, standard summary and the icon capsule at ${width}px`, async ({ page }) => {
    await signIn(page, "transfer-missing-file", width);
    await page.getByRole("option", { name: /海边日记.mp4/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "下载到 PC" }).click();
    await page.getByRole("button", { name: "确认下载" }).click();
    await openEnqueuedDownload(page);
    const task = page.getByRole("option", { name: /海边日记.mp4/ });
    await expect(task).toBeVisible();
    await task.click();
    // TOP-R1/R2 (revises TRF-UI-02-R2): actions then summary, summary last, in the title row.
    const titleRow = page.locator(".mp-content-title-row");
    const summary = titleRow.locator(".mp-selection-header");
    await expect(summary.getByLabel("已选 1 项")).toBeVisible();
    const topDelete = titleRow.getByRole("button", { name: "删除", exact: true });
    await expect(topDelete).toBeVisible();
    await expect(topDelete).toHaveClass(/mp-header-action/);
    await expect(topDelete).toHaveClass(/mp-btn--danger-tone/);
    // TOP-R2b: page-level actions stay while selected (the toggle renames to 取消全选);
    // no select-all switch in the summary.
    await expect(titleRow.getByRole("button", { name: "取消全选" })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "全部暂停" })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "全部继续" })).toBeVisible();
    await expect(summary.getByRole("switch")).toHaveCount(0);
    // TOP-R3: the same icon-only capsule as 全部文件 stays visible with the delete action.
    const bar = page.locator(".mp-selection-bar[data-open='true']");
    await expect(bar.getByRole("button", { name: "删除" })).toBeVisible();
    await expect(bar.getByText("删除")).toHaveCount(0);
    await expect(bar.locator("button:not(.mp-icon-button)")).toHaveCount(0);
    // The filter row no longer carries the selection capsule.
    await expect(page.locator(".mp-transfers-filter-row .mp-selection-header")).toHaveCount(0);
    // TOP-R2b: the page-level buttons never left; ⊖ only drops the selection delete.
    await summary.getByRole("button", { name: "取消选择" }).click();
    await expect(page.locator(".mp-selection-header")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "全选" })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "删除", exact: true })).toHaveCount(0);
    await expect(page.locator(".mp-selection-bar[data-open='true']")).toHaveCount(0);
  });
}

for (const { width, height } of [{ width: 1440, height: 900 }, { width: 980, height: 720 }]) {
  test(`trf_ui_03_total_speed_next_to_filters at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.goto("/?scenario=ui-active-transfers&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: /传输/ }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    // ui-active-transfers seeds a running task, so the total sits right after the chips.
    const total = page.locator(".mp-transfer-total-speed");
    await expect(total).toBeVisible();
    const chip = page.getByRole("button", { name: "已完成", exact: true });
    await expect(chip).toBeVisible();
    const chipBox = await chip.boundingBox();
    const totalBox = await total.boundingBox();
    expect(chipBox).not.toBeNull();
    expect(totalBox).not.toBeNull();
    expect(totalBox!.x - (chipBox!.x + chipBox!.width)).toBeGreaterThanOrEqual(0);
    expect(totalBox!.x - (chipBox!.x + chipBox!.width)).toBeLessThanOrEqual(16);
    expect(Math.abs((totalBox!.y + totalBox!.height / 2) - (chipBox!.y + chipBox!.height / 2)))
      .toBeLessThanOrEqual(2);
    const style = await total.evaluate((node) => {
      const cs = getComputedStyle(node);
      return { borderStyle: cs.borderTopStyle, borderWidth: cs.borderTopWidth, background: cs.backgroundColor };
    });
    expect(style.borderStyle).toBe("none");
    expect(style.borderWidth).toBe("0px");
    expect(style.background).toBe("rgba(0, 0, 0, 0)");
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
