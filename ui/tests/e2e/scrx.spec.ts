import { expect, test } from "@playwright/test";
import { backToLibrary, confirmScrapeOptions, openLibraryImport, openScrapePage } from "./helpers/library";

// SCRX S-lane end-to-end: the「同时下载字幕」checkbox (R14) and the「查找字幕」
// menu entries (R15) against the synthetic library scenario.
for (const width of [1440, 980]) {
  test(`SCRX subtitle checkbox and find-subtitle menu at ${width}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button("使用 Google 登录").click();
    await button("影库").click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();

    // R14: the checkbox sits in the card of the page next to 写入云盘 and defaults
    // to checked; a toggle is remembered when the look-up is started again.
    await button("刮削全部未刮削").click();
    await confirmScrapeOptions(page);
    await openScrapePage(page);
    const card = page.getByRole("region", { name: "查找进度" });
    await expect(card.getByText("查找完成 6 / 6", { exact: true })).toBeVisible();
    const subtitleFlag = card.getByRole("checkbox", { name: "同时下载字幕" });
    await expect(subtitleFlag).toBeChecked();
    await subtitleFlag.click();
    await expect(subtitleFlag).not.toBeChecked();
    await backToLibrary(page);
    await button("刮削全部未刮削").click();
    await confirmScrapeOptions(page);
    await openScrapePage(page);
    await expect(card.getByRole("checkbox", { name: "同时下载字幕" })).not.toBeChecked();
    await page.screenshot({ path: testInfo.outputPath("panel.png") });
    await backToLibrary(page);

    // R15: the work page's 更多 menu offers 查找字幕 and it enqueues.
    await page.locator(".mp-work-poster-wall").scrollIntoViewIfNeeded();
    await page.waitForTimeout(350);
    await page.locator(".mp-work-poster-wall .mp-work-poster-card .mp-work-poster-title").first().dblclick();
    await button("更多").click();
    await expect(page.getByRole("menuitem", { name: "查找字幕" })).toBeVisible();
    await page.getByRole("menuitem", { name: "查找字幕" }).click();
    await page.getByRole("navigation", { name: "面包屑" }).getByRole("button", { name: "影库", exact: true }).click();

    // R15: the works-wall multi-select menu offers the same 查找字幕 action.
    const posters = page.locator(".mp-work-poster-wall button.mp-work-poster");
    await posters.first().click();
    // The floating selection bar overlaps the card center at 980 px; click a
    // visible corner of the second poster.
    await posters.nth(1).click({ modifiers: ["Control"], position: { x: 8, y: 8 } });
    await expect(page.getByLabel("已选 2 部")).toBeVisible();
    await expect(button("查找字幕")).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath("selection.png") });
  });
}
