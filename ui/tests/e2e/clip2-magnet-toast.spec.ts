import { expect, test, type Page } from "@playwright/test";

// CLIP-2 e2e: focus-triggered magnet toast → 添加 opens the cloud dialog with
// the magnet prefilled, 忽略 suppresses the same link (synthetic fixture only).
async function signIn(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&delayMs=0&clipboardMagnet=magnet");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

function fireFocus(page: Page) {
  return page.evaluate(() => {
    window.dispatchEvent(new Event("focus"));
  });
}

function magnetBar(page: Page) {
  return page.locator(".mp-clipboard-magnet");
}

test("CLIP-2 toast 添加 prefills CloudCreateDialog", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const bar = magnetBar(page);
  await expect(bar).toBeVisible();
  await expect(bar).toContainText("检测到磁力链接");
  await expect(bar).toContainText("演示磁力链接");
  // CLIP-2b: the raw magnet URI never reaches the renderer.
  await expect(bar).not.toContainText("magnet:?");

  await bar.getByRole("button", { name: "添加", exact: true }).click();
  await expect(bar).toHaveCount(0);
  const dialog = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("演示磁力链接")).toBeVisible();
  // Prefilled, not submitted: one row waits for the user's 提交.
  await expect(dialog.getByRole("button", { name: "提交 1 行" })).toBeEnabled();
});

test("CLIP-2 忽略 suppresses the same link", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const bar = magnetBar(page);
  await expect(bar).toBeVisible();
  await bar.getByRole("button", { name: "忽略", exact: true }).click();
  await expect(bar).toHaveCount(0);
  // Same clipboard content after the throttle window: no re-prompt.
  await page.waitForTimeout(2_200);
  await fireFocus(page);
  await expect(magnetBar(page)).toHaveCount(0);
  await expect(page.getByRole("dialog", { name: "粘贴链接或打开种子" })).toHaveCount(0);
});
