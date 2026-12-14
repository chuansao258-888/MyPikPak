import { expect, test } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

for (const width of [1440, 980]) {
  test(`lib2_3_progress_button_lists_ops at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();

    // LIB2-3 / H0-L01: the seeded failed write (lib-work-40, quota) reaches the
    // header entry as 写入未完成 N — nothing is running, so it must not read 刮削中.
    const entry = page.getByRole("button", { name: /写入未完成 \d+/ });
    await expect(entry).toBeVisible({ timeout: 15_000 });
    await entry.click();
    const popover = page.getByRole("dialog", { name: "刮削进度" });
    await expect(popover).toBeVisible();
    const failure = popover.locator('li[data-state="failed"]').first();
    await expect(failure).toContainText("影库示例作品 40");
    await expect(failure).toContainText("失败");
    await expect(failure.getByRole("button", { name: "重试" })).toBeVisible();
    await failure.getByRole("button", { name: "放弃" }).click();
    await expect(popover).toHaveCount(0);
    await expect(page.getByRole("button", { name: /刮削中|写入未完成/ })).toHaveCount(0);
    expect(runtimeErrors).toEqual([]);
  });
}
