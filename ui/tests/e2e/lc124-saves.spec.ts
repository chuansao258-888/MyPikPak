import { expect, test, type Page } from "@playwright/test";
import { applyAppearance, paintWallpaper } from "./helpers/appearance";

async function openShareScenario(page: Page, width: number, height: number, kind: string, scenario = "normal") {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&clipboardShare=${kind}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const dialog = page.locator(".mp-clipboard-share-dialog");
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("夏日旅行")).toBeVisible();
  return dialog;
}

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
]) {
  test(`lc124 share save closes immediately, shows start then success notice at ${viewport.width}`, async ({ page }, testInfo) => {
    const dialog = await openShareScenario(page, viewport.width, viewport.height, "share-held");
    await dialog.getByRole("button", { name: "转存到网盘" }).click();
    // Dialog closes in the same frame before the held save resolves.
    await expect(page.locator(".mp-clipboard-share-dialog")).toHaveCount(0);
    await expect(page.locator(".mp-toast")).toContainText("正在保存…");
    await page.screenshot({ path: testInfo.outputPath(`lc124-start-${viewport.width}.png`), animations: "disabled" });

    await expect(page.locator(".mp-toast")).toContainText("已保存到「Pack From Shared」", { timeout: 5_000 });
    await page.screenshot({ path: testInfo.outputPath(`lc124-success-${viewport.width}.png`), animations: "disabled" });
  });

  test(`lc124 space failure shows lasting notice and restores dialog at ${viewport.width}`, async ({ page }, testInfo) => {
    const dialog = await openShareScenario(page, viewport.width, viewport.height, "share-space-full");
    await dialog.getByRole("button", { name: "转存到网盘" }).click();
    await expect(page.locator(".mp-clipboard-share-dialog")).toHaveCount(0);

    const region = page.locator(".mp-feedback-region");
    await expect(region).toBeVisible({ timeout: 5_000 });
    const viewButton = region.getByRole("button", { name: "查看" });
    await expect(viewButton).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath(`lc124-failure-${viewport.width}.png`), animations: "disabled" });

    await viewButton.click();
    const restored = page.locator(".mp-clipboard-share-dialog");
    await expect(restored).toBeVisible();
    await expect(restored.getByText("夏日旅行")).toBeVisible();
    await expect(restored.getByRole("button", { name: "重试" })).toBeVisible();

    const dark = await paintWallpaper(page, ["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)");
    for (const transparency of [0, 50, 100]) {
      await applyAppearance(page, dark, 95, transparency);
      await expect(restored).toBeVisible();
      await page.screenshot({
        path: testInfo.outputPath(`lc124-restored-${viewport.width}-t${transparency}.png`),
        animations: "disabled",
      });
    }
  });

  test(`lc124 ST-5 save ending while trash undo is up keeps undo and shows success after, never two toasts at ${viewport.width}`, async ({ page }) => {
    await page.addInitScript(() => {
      const state = { maxToasts: 0 };
      (window as unknown as { __lc124ToastStats?: typeof state }).__lc124ToastStats = state;
      const sample = () => {
        const count = document.querySelectorAll(".mp-toast").length;
        if (count > state.maxToasts) state.maxToasts = count;
      };
      const observer = new MutationObserver(sample);
      document.addEventListener("DOMContentLoaded", () => {
        sample();
        observer.observe(document.body, { childList: true, subtree: true });
      });
    });

    const dialog = await openShareScenario(page, viewport.width, viewport.height, "share-held", "m7b");
    await dialog.getByRole("button", { name: "转存到网盘" }).click();
    await expect(page.locator(".mp-clipboard-share-dialog")).toHaveCount(0);

    // Delete a file immediately while the 900 ms save is still in flight.
    const row = page.getByRole("option", { name: /海边日记/ });
    await row.click();
    await row.press("Delete");
    const undoBtn = page.getByRole("button", { name: "撤销", exact: true });
    await expect(undoBtn).toBeVisible();
    await expect(page.locator(".mp-toast")).toHaveCount(1);

    // Wait past the 900 ms held save: undo must stay visible and no second toast may appear.
    await page.waitForTimeout(1_200);
    await expect(undoBtn).toBeVisible();
    await expect(page.locator(".mp-toast")).toHaveCount(1);
    await expect(page.locator(".mp-toast")).not.toContainText("已保存到「Pack From Shared」");

    // Pressing undo restores the file and lets the waiting save success show afterwards.
    await undoBtn.click();
    await expect(page.locator(".mp-toast")).toContainText("已保存到「Pack From Shared」", { timeout: 5_000 });

    const stats = await page.evaluate(() => (window as unknown as { __lc124ToastStats?: { maxToasts: number } }).__lc124ToastStats);
    expect(stats?.maxToasts).toBe(1);
  });
}
