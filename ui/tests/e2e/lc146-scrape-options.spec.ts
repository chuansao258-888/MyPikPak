import { expect, test, type Page } from "@playwright/test";
import { applyAppearance, expectReadable, paintWallpaper } from "./helpers/appearance";
import { confirmScrapeOptions, openLibraryImport } from "./helpers/library";

async function openLibraryWithWorks(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("navigation").getByRole("button", { name: "影库", exact: true }).click();
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-wall button.mp-work-poster").first()).toBeVisible();
  // Dismiss the import notice before testing scrape notices.
  await expect(page.locator(".mp-toast")).toBeVisible();
  await page.locator(".mp-toast").waitFor({ state: "detached", timeout: 12_000 });
}

for (const width of [1440, 980]) {
  test(`lc146_cancel_starts_nothing_${width}`, async ({ page }) => {
    await openLibraryWithWorks(page, width);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: /^刮削 \d+ 部作品$/ });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("checkbox", { name: /覆盖已有封面/ })).not.toBeChecked();
    await expect(dialog.getByRole("checkbox", { name: /同时下载字幕/ })).toBeChecked();
    await expect(dialog.getByRole("checkbox", { name: /查到后自动写入云盘/ })).not.toBeChecked();
    await dialog.getByRole("button", { name: "取消", exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.locator(".mp-toast")).toHaveCount(0);
  });

  test(`lc146_batch_auto_write_notice_choose_${width}`, async ({ page }) => {
    await openLibraryWithWorks(page, width);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    await confirmScrapeOptions(page, { auto: true });

    const toast = page.locator(".mp-toast");
    await expect(toast.getByText(/^刮削完成 · /)).toBeVisible({ timeout: 12_000 });
    await toast.getByRole("button", { name: "去选择", exact: true }).click();

    await expect(page.locator(".mp-scrape-page")).toBeVisible();
    await expect(page.getByRole("button", { name: /^待选 [1-9]/ })).toHaveAttribute("aria-pressed", "true");

    const list = page.getByRole("listbox", { name: "刮削作品" });
    await list.getByRole("button", { name: "选择作品" }).first().click();
    const candidates = page.getByRole("dialog", { name: /有 2 部作品，选哪部？/ });
    await candidates.getByRole("radio", { name: /特别版/ }).click();
    await candidates.getByRole("button", { name: "用这部", exact: true }).click();

    await expect(page.getByRole("button", { name: /^待选 0/ })).toBeVisible({ timeout: 8_000 });
    await expect(page.getByRole("button", { name: /^已写入 [1-9]/ })).toBeVisible({ timeout: 8_000 });
  });

  test(`lc146_dialog_hint_readable_dark_t100_${width}`, async ({ page }) => {
    await openLibraryWithWorks(page, width);
    const dark = await paintWallpaper(page, ["#0a0e16", "#161d2a"], "#2a3344");
    await applyAppearance(page, dark, 60, 100);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: /^刮削 \d+ 部作品$/ });
    await expect(dialog).toBeVisible();
    await expectReadable(page, [".mp-dialog-panel .mp-checkbox-hint"], `LC-146 dialog hint dark t100 ${width}`);
  });
}
