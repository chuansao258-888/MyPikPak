import { expect, test, type Page } from "@playwright/test";

// CLIP-1 e2e: focus-triggered share toast → 转存 prefills the existing
// 查看分享码 dialog (synthetic fixture, preview scenario only).
async function signIn(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7a&delayMs=0&clipboardShare=share");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

function fireFocus(page: Page) {
  return page.evaluate(() => { window.dispatchEvent(new Event("focus")); });
}

function shareBar(page: Page) {
  return page.locator(".mp-clipboard-share");
}

test("CLIP-1 toast transfer prefills dialog", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const bar = shareBar(page);
  await expect(bar).toBeVisible();
  await expect(bar).toContainText("检测到分享链接");
  // CLIP-1d: the passcode is never shown in plaintext on the bar.
  await expect(bar).not.toContainText("k7f2");
  await bar.getByRole("button", { name: "转存", exact: true }).click();
  await expect(bar).toHaveCount(0);
  const dialog = page.getByRole("dialog", { name: "查看分享码" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByLabel("分享码")).toHaveValue("CLIP1DEMO0000000000A");
  await expect(dialog.getByLabel("提取码")).toHaveValue("k7f2");
});

test("CLIP-1 ignore suppresses the same content", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const bar = shareBar(page);
  await expect(bar).toBeVisible();
  await bar.getByRole("button", { name: "忽略", exact: true }).click();
  await expect(bar).toHaveCount(0);
  // Same clipboard content after the throttle window: no re-prompt.
  await page.waitForTimeout(2_200);
  await fireFocus(page);
  await expect(shareBar(page)).toHaveCount(0);
});
