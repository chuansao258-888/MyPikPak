import { expect, test } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
];

for (const { width, height } of VIEWPORTS) {
  test(`LC-96 an open work follows subtitle and cover changes at ${width}x${height}`, async ({ page }, testInfo) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();

    const search = page.getByRole("textbox", { name: "搜索番号、片名、演员…" });
    await search.fill("ABP-103");
    const poster = page.locator('.mp-work-poster-wall [data-work-id="lib-work-04"]');
    await expect(poster).toBeVisible({ timeout: 12_000 });
    await poster.locator(".mp-work-poster-title").dblclick();

    const heading = page.locator(".mp-work-heading h1");
    await expect(heading).toBeVisible();
    const headingText = await heading.textContent();
    await expect(page.locator(".mp-lib-subtitle-files")).toHaveCount(0);
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("menuitem", { name: "查找字幕" }).click();

    await expect(heading).toHaveText(headingText ?? "");
    await expect(page.getByText("ABP-103.zh.srt", { exact: true })).toBeVisible({ timeout: 10_000 });
    const panel = page.getByTestId("library-content-panel");
    expect(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1)).toBe(true);
    await page.screenshot({ path: testInfo.outputPath(`lc96-${width}-subtitle.png`), animations: "disabled" });

    const cover = page.locator(".mp-work-cover");
    await expect(cover).toHaveAttribute("data-work-thumbnail", "lib-work-04-video");
    await page.evaluate(() => window.previewDriveChangeTest?.addCover?.("lib-work-04", "fanart.jpg"));
    await expect(cover).toHaveAttribute("data-work-thumbnail", "lib-work-04-fanart");
    await expect.poll(async () => cover.locator("img.mp-cover-foreground").first().evaluate((image) =>
      (image as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
    await expect(heading).toHaveText(headingText ?? "");

    expect(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1)).toBe(true);
    await page.screenshot({ path: testInfo.outputPath(`lc96-${width}-cover.png`), animations: "disabled" });
    expect(runtimeErrors).toEqual([]);
  });
}
