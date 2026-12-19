import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, width: number, scenario = "normal") {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  // Keep preview prepare/enqueue responses late so optimistic UI is observable.
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=1200`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible({ timeout: 10_000 });
}

for (const width of [1440, 980]) {
  test(`ux01 optimistic download appears before preview response at ${width}px`, async ({ page }) => {
    await signIn(page, width);
    await page.getByRole("option", { name: /海边日记.mp4/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "下载到 PC" }).click();
    const dialog = page.getByRole("dialog", { name: "下载到 PC" });
    await expect(dialog).toBeVisible();
    const confirm = dialog.getByRole("button", { name: "确认下载" });
    await expect(confirm).toBeEnabled({ timeout: 5_000 });

    const requestedAt = Date.now();
    await confirm.click();

    await expect(dialog).toHaveCount(0, { timeout: 500 });
    const toast = page.locator(".mp-toast");
    await expect(toast).toContainText("已加入下载队列", { timeout: 500 });
    await expect(toast.getByRole("button", { name: "查看", exact: true })).toBeVisible({ timeout: 500 });
    expect(Date.now() - requestedAt).toBeLessThan(1000);
    await toast.getByRole("button", { name: "查看", exact: true }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    const row = page.locator('.mp-task-row[data-task-id^="pending:"]').filter({ hasText: "海边日记.mp4" });
    await expect(row).toBeVisible();
    await expect(row).toHaveAttribute("data-state", "preparing");
  });
}

test("ux01 failed enqueue settles the optimistic row to 未加入 with retry", async ({ page }) => {
  await signIn(page, 1440, "transfer-enqueue-fail");
  await page.getByRole("option", { name: /海边日记.mp4/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "下载到 PC" }).click();
  await page.getByRole("dialog", { name: "下载到 PC" }).getByRole("button", { name: "确认下载" }).click({ timeout: 5_000 });
  await page.locator(".mp-toast").getByRole("button", { name: "查看", exact: true }).click();
  const row = page.locator('.mp-task-row[data-task-id^="pending:"]').filter({ hasText: "海边日记.mp4" });
  await expect(row).toHaveAttribute("data-state", "preparing");
  await expect(row).toHaveAttribute("data-state", "notAdded", { timeout: 5_000 });
  await expect(row.getByRole("button", { name: /重试/ })).toBeVisible();
  const errorText = "本地下载记录存储不可用，未加入队列；登录与浏览不受影响。";
  await expect(row.locator(".mp-task-failure")).toHaveText(errorText);
  // R17 + FB-21 (user 2026-12-19): a failure is reported once as a persistent T3 notice (no toast),
  // alongside the row state; never twice.
  await expect(page.locator(".mp-inline-notice").filter({ hasText: errorText })).toHaveCount(1);
});

test("ux01 the enqueue toast mounts once (no flash when the backend answers)", async ({ page }) => {
  await signIn(page, 1440);
  await page.evaluate(() => {
    const w = window as Window & { __toastMounts?: number };
    w.__toastMounts = 0;
    new MutationObserver((records) => {
      for (const record of records) for (const node of record.addedNodes) {
        if (node instanceof HTMLElement && (node.matches(".mp-toast") || node.querySelector(".mp-toast"))) w.__toastMounts! += 1;
      }
    }).observe(document.body, { childList: true, subtree: true });
  });
  await page.getByRole("option", { name: /海边日记.mp4/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "下载到 PC" }).click();
  await page.getByRole("dialog", { name: "下载到 PC" }).getByRole("button", { name: "确认下载" }).click({ timeout: 5_000 });
  await expect(page.locator(".mp-toast")).toContainText("已加入下载队列", { timeout: 500 });
  // delayMs=1200: wait past the backend answer, then the toast must still be the first mount.
  await page.waitForTimeout(2_500);
  expect(await page.evaluate(() => (window as Window & { __toastMounts?: number }).__toastMounts)).toBe(1);
});
