import { expect, test } from "@playwright/test";

test("opens, cancels, and confirms the close dialog", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=ui-active-transfers&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
  await page.evaluate(() => window.previewWindowCloseTest!.trigger(0));
  await expect(page.getByRole("dialog", { name: "退出 MyPikPak？" })).toHaveCount(0);
  await page.evaluate(() => window.previewWindowCloseTest!.trigger(1));
  await page.evaluate(() => window.previewWindowCloseTest!.trigger(1));
  const dialog = page.getByRole("dialog", { name: "退出 MyPikPak？" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "取消" }).click();
  await expect(dialog).toHaveCount(0);
  await page.evaluate(() => window.previewWindowCloseTest!.trigger(1));
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "退出" }).click();
  await expect(dialog).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.previewWindowCloseTest!.calls.confirm)).toEqual([4]);
});
