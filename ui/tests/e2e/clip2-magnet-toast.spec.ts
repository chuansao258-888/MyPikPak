import { expect, test, type Page } from "@playwright/test";

// CLIP-3a/3c e2e: focus-triggered detection opens the magnet modal dialog with
// a 16:10 preview card; 立即添加 transitions it in place to the SpeedSave
// result card, 高级添加 prefills CloudCreateDialog and 忽略 suppresses (fixture
// only).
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

function magnetDialog(page: Page) {
  return page.getByRole("dialog", { name: "发现磁力链接" });
}

test("CLIP-3c 立即添加云下载 transitions to the preview result card", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const dialog = magnetDialog(page);
  await expect(dialog).toBeVisible();
  const card = dialog.locator(".mp-clipboard-preview");
  await expect(card).toHaveAttribute("data-phase", "confirm");
  await expect(card).toContainText("演示磁力链接");
  // CLIP-3c: the short fingerprint badge replaces the old raw capsule.
  await expect(card).toContainText("a1b2c3d4");
  // CLIP-2b: the raw magnet URI never reaches the renderer.
  await expect(dialog).not.toContainText("magnet:?");
  await expect(dialog).toContainText("保存位置");

  await dialog.getByRole("button", { name: "立即添加云下载", exact: true }).click();
  // The dialog stays up and switches in place instead of closing abruptly.
  await expect(card).toHaveAttribute("data-phase", "result", { timeout: 5_000 });
  await expect(card).toContainText("云下载任务 1");
  await expect(card).toContainText("已确认");
  await expect(card.locator(".mp-clipboard-preview-image")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "查看云下载", exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "完成", exact: true }).click();
  await expect(dialog).toHaveCount(0);
});

test("CLIP-3c 高级添加 prefills CloudCreateDialog", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const dialog = magnetDialog(page);
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "高级添加", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const create = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
  await expect(create).toBeVisible();
  await expect(create.getByText("演示磁力链接")).toBeVisible();
  // Prefilled, not submitted: one row waits for the user's 提交.
  await expect(create.getByRole("button", { name: "添加 1 个任务" })).toBeEnabled();
});

test("CLIP-3c 忽略 suppresses the same link", async ({ page }) => {
  await signIn(page);
  await fireFocus(page);
  const dialog = magnetDialog(page);
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "忽略", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  // Same clipboard content after the throttle window: no re-prompt.
  await page.waitForTimeout(2_200);
  await fireFocus(page);
  await expect(magnetDialog(page)).toHaveCount(0);
  await expect(page.getByRole("dialog", { name: "粘贴链接或打开种子" })).toHaveCount(0);
});
