import { expect, test, type Page } from "@playwright/test";
import path from "node:path";
import { openM4 } from "./m4-helpers";

const SHOT_DIR = path.resolve(import.meta.dirname, "../../dist/playwright/files-empty-state");
const EMPTY = "此文件夹为空";

async function openFolder(page: Page, width: number, name: string, query: string) {
  await openM4(page, "m4-writes", query);
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.getByRole("option", { name }).dblclick();
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
}

async function createFolder(page: Page, width: number, name: string) {
  if (width === 980) {
    await page.getByRole("button", { name: "更多操作", exact: true }).click();
    await page.getByRole("menuitem", { name: "新建文件夹", exact: true }).click();
  } else {
    await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  }
  const dialog = page.getByRole("dialog", { name: "新建文件夹" });
  await dialog.getByRole("textbox").fill(name);
  await dialog.getByRole("button", { name: "创建" }).click();
  return dialog;
}

for (const width of [1440, 980]) {
  test(`LC-1 a new folder in an empty folder shows at once and stays at ${width}px`, async ({ page }) => {
    await openFolder(page, width, "空归档夹", "&writeDelayMs=1500");
    await expect(page.getByText(EMPTY, { exact: true })).toBeVisible();
    await page.screenshot({ path: path.join(SHOT_DIR, `empty-${width}.png`) });
    const dialog = await createFolder(page, width, "第一个目录");
    const row = page.getByRole("option", { name: /第一个目录/ });
    await expect(row).toHaveAttribute("data-entry-id", /^pending:/, { timeout: 500 });
    await expect(page.getByText(EMPTY, { exact: true })).toHaveCount(0);
    await expect(row).toHaveAttribute("data-entry-id", /^preview-new-/, { timeout: 3000 });
    await expect(dialog).toHaveCount(0);
    await expect(row).toBeVisible();
    await expect(page.getByText(EMPTY, { exact: true })).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOT_DIR, `created-${width}.png`) });
  });

  test(`LC-1 a failed create returns to the empty state at ${width}px`, async ({ page }) => {
    await openFolder(page, width, "空归档夹", "&writeDelayMs=600&writeFailure=create");
    const dialog = await createFolder(page, width, "失败目录");
    await expect(page.getByRole("option", { name: /失败目录/ })).toHaveCount(1, { timeout: 500 });
    await expect(page.getByRole("option")).toHaveCount(0, { timeout: 2000 });
    await expect(page.getByText(EMPTY, { exact: true })).toBeVisible();
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "取消" }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByText(EMPTY, { exact: true })).toBeVisible();
  });

  test(`LC-1 deleting every row shows the empty state at once and undo brings the rows back at ${width}px`, async ({ page }) => {
    await openFolder(page, width, "2026 夏季归档", "&writeDelayMs=600");
    const rows = page.getByRole("option");
    await expect(rows).toHaveCount(2);
    const ids = await rows.evaluateAll((all) => all.map((row) => row.getAttribute("data-entry-id")));
    await rows.first().click();
    await rows.last().click({ modifiers: ["Control"] });
    await rows.last().press("Delete");
    await expect(page.getByText(EMPTY, { exact: true })).toBeVisible({ timeout: 300 });
    await expect(rows).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOT_DIR, `deleted-${width}.png`) });
    await page.getByRole("button", { name: "撤销", exact: true }).click();
    await expect(rows).toHaveCount(2);
    expect(await rows.evaluateAll((all) => all.map((row) => row.getAttribute("data-entry-id")))).toEqual(ids);
    await expect(page.getByText(EMPTY, { exact: true })).toHaveCount(0);
  });
}

// LC-R1: the loaded rows are gone while the next page is still on its way.
for (const width of [1440, 980]) {
  test(`LC-R1 zero rows with a further page pending shows the loading state at ${width}px`, async ({ page }) => {
    await openM4(page, "m4-writes", "&driveTest=1");
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await expect(page.getByRole("option", { name: "旅行照片" })).toBeVisible();
    await page.evaluate(() => window.previewDriveTest!.hold());
    await page.getByRole("option", { name: "旅行照片" }).dblclick();
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
    const rows = page.getByRole("option");
    await expect(rows).toHaveCount(4);
    await rows.first().click();
    await page.getByRole("button", { name: "全选", exact: true }).click();
    await rows.first().press("Delete");
    await expect(rows).toHaveCount(0);
    await expect(page.locator(".mp-files-root").getByRole("status", { name: "正在加载…" })).toBeVisible({ timeout: 300 });
    await expect(page.getByText(EMPTY, { exact: true })).toHaveCount(0);
    await page.screenshot({ path: path.resolve(import.meta.dirname, `../../dist/playwright/lc15/files-pending-page-${width}.png`) });
    await page.evaluate(() => window.previewDriveTest!.release());
    await expect(rows.first()).toBeVisible();
    await expect(page.locator(".mp-files-root").getByRole("status", { name: "正在加载…" })).toHaveCount(0);
  });
}
