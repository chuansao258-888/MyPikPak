// Rows of 传输 (docs/plans/transfers-rows-013.md, TRF-R1 to R6) at 1440 and 980.
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openNav, signInAt } from "./helpers/lc15-pages";
import { expectSingleOpenBar } from "./helpers/selectionBar";

const SHOTS = path.resolve(import.meta.dirname, "../../../.local/runs/r018/shots");
const shot = (page: Page, name: string) => page.screenshot({ path: path.join(SHOTS, name), animations: "disabled" });
const counted = (page: Page, count: number) => page.locator(`.mp-selection-header [aria-label="已选 ${count} 项"]`);

for (const width of [1440, 980]) {
  test(`trf_rows_uploads_${width}: kinds, one selection over folders and files, one delete`, async ({ page }) => {
    await signInAt(page, width, "m7b", "&lupState=mixed");
    await openNav(page, "传输");
    await page.locator(".mp-transfer-scope").getByRole("button", { name: "本地上传", exact: true }).click();
    const rows = page.locator(".mp-task-row");
    await expect(rows.first()).toBeVisible();
    await expect(page.getByRole("button", { name: /^更多操作/ })).toHaveCount(0);
    const all = await rows.count();
    const kinds = page.getByRole("group", { name: "按上传类型筛选" });
    for (const row of await rows.all()) await expect(row.locator(".mp-task-actions button").last()).toHaveCSS("opacity", "1");
    await shot(page, `trf-uploads-${width}.png`);
    await kinds.getByRole("button", { name: /^单独文件/ }).click();
    expect(await rows.count()).toBeLessThan(all);
    await shot(page, `trf-uploads-files-${width}.png`);
    await kinds.getByRole("button", { name: /^单独文件/ }).click();
    await expect(rows).toHaveCount(all);

    await rows.first().click();
    await rows.last().click({ modifiers: ["Shift"] });
    await expect(counted(page, all)).toBeVisible();
    expect(await page.evaluate(() => window.getSelection()?.toString())).toBe("");
    await expect(page.locator(".mp-selection-header").getByRole("button", { name: "移除任务" })).toHaveCount(0);
    await expect((await expectSingleOpenBar(page)).getByRole("button", { name: "移除任务", exact: true })).toBeVisible();
    await rows.nth(1).locator(".mp-select-circle").click();
    await expect(counted(page, all - 1)).toBeVisible();
    await expect(rows.nth(1).locator(".mp-select-circle-ring")).toHaveCSS("opacity", "1");
    await shot(page, `trf-uploads-selected-${width}.png`);
  });

  test(`trf_rows_cloud_${width}: several records leave at once`, async ({ page }) => {
    await signInAt(page, width, "m5b");
    await openNav(page, "传输");
    await page.locator(".mp-transfer-scope").getByRole("button", { name: "云下载", exact: true }).click();
    const rows = page.locator(".mp-cloud-task");
    await page.getByRole("button", { name: "已完成", exact: true }).click();
    await expect(rows.first()).toBeVisible();
    await shot(page, `trf-cloud-${width}.png`);
    const all = await rows.count();
    await page.getByRole("button", { name: "全选", exact: true }).click();
    await expect(counted(page, all)).toBeVisible();
    await shot(page, `trf-cloud-selected-${width}.png`);
    await (await expectSingleOpenBar(page)).getByRole("button", { name: "删除", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: /移除/ });
    await expect(dialog).toBeVisible();
    await shot(page, `trf-cloud-confirm-${width}.png`);
    await dialog.getByRole("button", { name: "移除记录", exact: true }).click();
    await expect(rows).toHaveCount(0);
    await expect(page.getByText("已移除任务记录。", { exact: true })).toBeVisible();
  });
}
