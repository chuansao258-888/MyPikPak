import { expect, test } from "@playwright/test";
import { backToLibrary, openLibraryImport } from "./helpers/library";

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

    // LIB2-3 / H0-L01 / SCT-7: the seeded failed write (lib-work-40, quota) is named in the ··· menu;
    // nothing is running, so no header entry reads 刮削中.
    const manage = page.getByRole("button", { name: "管理影库文件夹", exact: true });
    await manage.click();
    const entry = page.getByRole("menuitem", { name: /查看未完成的写入（\d+）/ });
    await expect(entry).toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole("button", { name: /刮削中|写入未完成/ })).toHaveCount(0);
    await entry.click();
    await expect(page.locator("[data-page-shell]")).toHaveCount(0);
    const scrape = page.locator(".mp-scrape-page");
    await expect(scrape).toBeVisible();
    const failure = scrape.locator('[data-task-id="lib-work-40"]');
    await expect(failure).toContainText("影库示例作品 40");
    await expect(failure).toHaveAttribute("data-state", "failed");
    await expect(failure.getByRole("button", { name: "重试" })).toBeVisible();
    await failure.getByRole("button", { name: "放弃" }).click();
    await expect(failure).toHaveCount(0);
    await expect(scrape.getByText("没有正在刮削的作品", { exact: true })).toBeVisible();
    await backToLibrary(page);
    await manage.click();
    await expect(page.getByRole("menuitem", { name: /查看未完成的写入/ })).toHaveCount(0);
    await expect(page.getByRole("button", { name: /刮削中|写入未完成/ })).toHaveCount(0);
    expect(runtimeErrors).toEqual([]);
  });
}
