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

test("HIST-UX grouped list, row actions, clear confirmation, and empty state at 1440", async ({ page }) => {
  await openHistory(page, "history-list");

  await expect(page.locator(".mp-history-list-panel")).toHaveCount(1);
  await expect(page.locator(".mp-history-group-title").first()).toBeVisible();
  await expect(page.locator(".mp-history-thumb").first()).toHaveCSS("width", "88px");
  await expect(page.locator(".mp-history-thumb").first()).toHaveCSS("height", "50px");
  await expect(page.getByRole("button", { name: "全部", exact: true })).toHaveText("全部");

  // HIST-UX: action controls appear on hover and when the row contains keyboard focus.
  const firstRow = page.locator(".mp-history-row").first();
  await firstRow.hover();
  await expect(firstRow.getByRole("button", { name: "继续播放" })).toBeVisible();
  await expect(firstRow.getByRole("button", { name: /打开所在文件夹/ })).toBeVisible();
  await firstRow.focus();
  await expect(firstRow.locator(".mp-history-row-actions")).toHaveCSS("opacity", "1");

  // FB-1c: preview history contains video rows only.
  await expect(page.getByRole("button", { name: "打开", exact: true })).toHaveCount(0);
  const videoRowsOnly = await page.locator(".mp-history-row").evaluateAll((rows) =>
    rows.length > 0 && rows.every((row) => row.textContent?.includes(".mp4")),
  );
  expect(videoRowsOnly).toBe(true);
  await page.screenshot({ path: "dist/screenshots/history-list.png" });

  await page.getByRole("button", { name: "清除播放历史", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "清除播放历史？" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText(/此操作会同步清除 PikPak 播放历史，不影响云盘文件。/)).toBeVisible();
  const dialogBox = await dialog.boundingBox();
  // UI-R69: compact confirmation alert uses 380px width.
  expect(Math.round(dialogBox!.width)).toBe(380);

  await dialog.getByRole("button", { name: "确认清除" }).click();
  await expect(page.getByText("暂无播放历史")).toBeVisible();
  await expect(page.getByText("播放过的视频会出现在这里")).toBeVisible();
});

test("history error retry and HIST-UX layout at 980x700", async ({ page }) => {
  await openHistory(page, "history-error", 980, 700);
  await expect(page.getByText("无法读取播放历史，请重试。")).toBeVisible();
  await page.getByRole("button", { name: "重试" }).click();
  await expect(page.getByText("展览记录.mp4")).toBeVisible();
  await expect(page.locator(".mp-history-list-panel")).toHaveCount(1);
  await expect(page.locator(".mp-history-thumb").first()).toHaveCSS("width", "88px");
  await expect(page.locator(".mp-history-thumb").first()).toHaveCSS("height", "50px");
  await page.screenshot({ path: "dist/screenshots/history-list-980.png" });

  const overflow = await page.evaluate(() => {
    const doc = document.documentElement;
    return doc.scrollWidth > doc.clientWidth;
  });
  expect(overflow).toBe(false);

});
