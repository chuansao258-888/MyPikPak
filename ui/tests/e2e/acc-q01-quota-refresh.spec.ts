import { expect, test, type Page } from "@playwright/test";
import { trashNav } from "./m4-helpers";

// Preview quota model (ACC-Q01): default used = 128 GiB. Moving 海边日记.mp4 (632,291,328 B)
// to trash subtracts its size; emptying the trash subtracts the purged rows (632,291,328 +
// 8,493,465 + 12,897,484 + 44,669,337 + 2,411,724 + the re-added moved item = 1,333,054,666 B).
const BASE_USED = 128 * 1024 ** 3;
const MOVED_BYTES = 632291328;
// At empty time synthetic-a's trash holds the 5 sized fixture rows (700,763,338 B total,
// counting trash-video-1's own 632,291,328 B) plus the just-moved item.
const EMPTIED_BYTES = MOVED_BYTES + 632291328 + 8493465 + 12897484 + 44669337 + 2411724;

async function signInM7b(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const usedText = (page: Page) => page.locator(".mp-sidebar-quota-value strong");
const quotaBar = (page: Page) => page.locator(".mp-sidebar-account [role=progressbar]");
const summaryCalls = (page: Page) =>
  page.evaluate(() => window.previewAccountQuota?.calls.getSecuritySummary ?? -1);

test("ACC-Q01 sidebar storage refreshes after trash and empty, with no idle polling", async ({ page }) => {
  await signInM7b(page);
  await expect(usedText(page)).toHaveText("128 GB");
  expect(await summaryCalls(page)).toBeGreaterThan(0);

  // Move to trash -> the committed success re-reads the summary within 2.5 s.
  const row = page.getByRole("option", { name: /海边日记/ });
  await row.click();
  await row.press("Delete");
  await expect(page.getByRole("button", { name: "撤销", exact: true })).toBeVisible();
  await expect(usedText(page)).toHaveText("127 GB", { timeout: 2500 });
  await expect(quotaBar(page)).toHaveAttribute("aria-valuenow", String(BASE_USED - MOVED_BYTES));

  // Empty the trash -> updates again.
  await trashNav(page).click();
  await page.getByRole("button", { name: "清空回收站", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "清空回收站" });
  await dialog.getByRole("button", { name: "清空回收站", exact: true }).click();
  await expect(page.getByText("回收站为空", { exact: true })).toBeVisible();
  await expect(usedText(page)).toHaveText("126 GB", { timeout: 2500 });
  await expect(quotaBar(page)).toHaveAttribute("aria-valuenow", String(BASE_USED - MOVED_BYTES - EMPTIED_BYTES));

  // No polling: while idle, 5 s must produce zero extra getSecuritySummary calls.
  await page.waitForTimeout(2500);
  const callsWhenIdle = await summaryCalls(page);
  expect(callsWhenIdle).toBeGreaterThan(0);
  await page.waitForTimeout(5000);
  expect(await summaryCalls(page)).toBe(callsWhenIdle);
  await expect(usedText(page)).toHaveText("126 GB");
});
