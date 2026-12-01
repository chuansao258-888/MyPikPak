import { expect, test, type Page } from "@playwright/test";

async function openHistory(page: Page, scenario: string, width = 1440, height = 900) {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "播放历史" }).click();
  await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
}

test("190 list, 190a grid, 191 clear confirmation, and 192 empty state", async ({ page }) => {
  await openHistory(page, "history-list");

  const chipAll = await page.getByRole("button", { name: "全部", exact: true }).boundingBox();
  const chipResumable = await page.getByRole("button", { name: "可续播", exact: true }).boundingBox();
  const chipUnavailable = await page.getByRole("button", { name: "已失效", exact: true }).boundingBox();
  expect(Math.round(chipAll!.height)).toBe(30);
  expect(Math.round(chipResumable!.height)).toBe(30);
  expect(Math.round(chipUnavailable!.height)).toBe(30);

  // MU-14 / M8-R27: image entry shows 打开 and no size text
  await expect(page.getByRole("button", { name: "打开" })).toBeVisible();
  // MU-26: 已失效 left edge aligns with time column (within 1 px)
  const timeMetaBox = await page.locator(".mp-history-row-meta").nth(0).boundingBox();
  const unavailableMetaBox = await page.locator(".mp-history-row-meta").nth(1).boundingBox();
  expect(Math.abs(timeMetaBox!.x - unavailableMetaBox!.x)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: "dist/screenshots/history-list.png" });

  // Switch to grid (190a)
  await page.getByRole("button", { name: "网格视图" }).click();
  await expect(page.locator(".mp-history-grid").first()).toBeVisible();
  await page.screenshot({ path: "dist/screenshots/history-grid.png" });

  // Switch back to list (190) and open 191 clear dialog
  await page.getByRole("button", { name: "列表视图" }).click();
  await page.getByRole("button", { name: "清除播放历史" }).click();
  const dialog = page.getByRole("dialog", { name: "清除播放历史？" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText(/只清除此账号在本机的播放记录，不影响云盘文件。/)).toBeVisible();
  const dialogBox = await dialog.boundingBox();
  expect(Math.round(dialogBox!.width)).toBe(620);

  await dialog.getByRole("button", { name: "确认清除" }).click();
  await expect(page.getByText("暂无播放历史")).toBeVisible();
  await expect(page.getByText("播放过的视频和图片会出现在这里")).toBeVisible();
});

test("history error retry and 980x700 no horizontal overflow", async ({ page }) => {
  await openHistory(page, "history-error", 980, 700);
  await expect(page.getByText("无法读取播放历史，请重试。")).toBeVisible();
  await page.getByRole("button", { name: "重试" }).click();
  await expect(page.getByText("展览记录.mp4")).toBeVisible();

  const overflow = await page.evaluate(() => {
    const doc = document.documentElement;
    return doc.scrollWidth > doc.clientWidth;
  });
  expect(overflow).toBe(false);

  await page.getByRole("button", { name: "网格视图" }).click();
  await expect(page.locator(".mp-history-grid").first()).toBeVisible();
  const gridOverflow = await page.evaluate(() => {
    const doc = document.documentElement;
    return doc.scrollWidth > doc.clientWidth;
  });
  expect(gridOverflow).toBe(false);
});
