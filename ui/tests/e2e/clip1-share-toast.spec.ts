import { expect, test, type Page } from "@playwright/test";

// CLIP-3a/3d e2e: focus-triggered detection opens a modal preview dialog, and
// 转存 prefills the existing 查看分享码 dialog (synthetic fixture only).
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

function shareDialog(page: Page) {
  return page.getByRole("dialog", { name: "发现分享链接" });
}

test("CLIP-3d modal dialog transfer prefills the share-code dialog", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const dialog = shareDialog(page);
  await expect(dialog).toBeVisible();
  // CLIP-3a: a centred modal dialog, not the old bottom capsule.
  await expect(dialog.locator(".mp-clipboard-preview")).toBeVisible();
  // CLIP-1d: the passcode is announced but never shown in plaintext.
  await expect(dialog).toContainText("已含提取码");
  await expect(dialog).not.toContainText("k7f2");
  await dialog.getByRole("button", { name: "转存", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const codeDialog = page.getByRole("dialog", { name: "查看分享码" });
  await expect(codeDialog).toBeVisible();
  await expect(codeDialog.getByLabel("分享码")).toHaveValue("CLIP1DEMO0000000000A");
  await expect(codeDialog.getByLabel("提取码")).toHaveValue("k7f2");
});

test("CLIP-3d 忽略 suppresses the same content", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const dialog = shareDialog(page);
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "忽略", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  // Same clipboard content after the throttle window: no re-prompt.
  await page.waitForTimeout(2_200);
  await fireFocus(page);
  await expect(shareDialog(page)).toHaveCount(0);
});
