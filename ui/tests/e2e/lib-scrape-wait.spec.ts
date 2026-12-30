import { expect, test, type Page } from "@playwright/test";
import { backToLibrary, confirmScrapeOptions, openLibraryImport, openScrapePage } from "./helpers/library";

async function importSeeds(page: Page, width: number) {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

async function openLibrary(page: Page, width: number, stepDelayMs: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&chrome=hidden&delayMs=0&scrapeStepDelayMs=${stepDelayMs}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await importSeeds(page, width);
}

for (const width of [1440, 980]) {
  test(`LIB-B29/B33 early row, other page, back and results at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width, 2000);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    await confirmScrapeOptions(page);
    // SCT-7: no panel for many works; the notice leads to the page.
    await expect(page.getByRole("complementary", { name: "刮削预览" })).toHaveCount(0);
    await page.getByRole("button", { name: "查看", exact: true }).click();
    await expect(page.locator("[data-page-shell]")).toHaveCount(0);
    const scrape = page.locator(".mp-scrape-page");
    await expect(scrape).toBeVisible();

    // LIB-B29: the first detail paints before the outcome; the row waits and cannot be written.
    const earlyRow = scrape.locator('.mp-task-row[data-state="searching"]').filter({ hasText: "桜井みお" }).last();
    await expect(earlyRow).toBeVisible({ timeout: 5_000 });
    await expect(earlyRow.locator(".mp-scrape-page-result")).toContainText("查找中");
    await expect(earlyRow.locator(".mp-scrape-page-result")).toContainText("正在匹配封面");
    const card = page.getByRole("region", { name: "查找进度" });
    await earlyRow.locator(".mp-task-name").click();
    await expect(card.getByRole("button", { name: "写入云盘（0）", exact: true })).toBeDisabled();

    // The job goes on while another page is shown, and the page reports it on return.
    await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
    await expect(page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true })).toHaveAttribute("aria-current", "page");
    await backToLibrary(page);
    // SCT-7: the header of 影库 has no entry for the look-up any more.
    await expect(page.getByRole("button", { name: "正在查找", exact: true })).toHaveCount(0);
    await openScrapePage(page);
    await expect(card).toContainText(/正在查找 \d+ \/ 6/);
    await expect(card).toContainText(/已匹配 \d+ 部/);
    await expect(card).toContainText("可以切换页面，查找会继续");

    // LIB-B33: the page has every completed result.
    await expect(card.getByText("查找完成 6 / 6", { exact: true })).toBeVisible({ timeout: 20_000 });
    await expect(scrape.locator('.mp-task-row[data-state="matched"] .mp-scrape-page-result').first()).toContainText("匹配");
    // Six works of the look-up and the seeded unfinished write.
    await expect(scrape.locator('.mp-task-row:not([data-task-id="lib-work-40"])')).toHaveCount(6);
    // SCT-V4: every work has its name.
    await expect(scrape.locator(".mp-task-name").filter({ hasText: /未命名作品|正在读取/ })).toHaveCount(0);
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B33b a single work joins a running job at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width, 5000);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    await confirmScrapeOptions(page);
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel).toHaveCount(0);
    const scrape = await openScrapePage(page);
    const progress = page.getByRole("region", { name: "查找进度" });
    await expect(progress).toContainText(/\/ 6/);
    await backToLibrary(page);

    await page.getByRole("button", { name: /^未刮削/ }).click();
    const card = page.locator(".mp-work-poster-wall .mp-work-poster-card").first();
    const title = (await card.locator(".mp-work-poster-title").textContent())?.trim() ?? "";
    await card.locator("button.mp-work-poster").dblclick();
    await page.getByRole("button", { name: "更多" }).click();
    await page.getByRole("menuitem", { name: "刮削", exact: true }).click();

    await expect(panel).toBeVisible();
    const single = panel.locator(".mp-scrape-row");
    // LIB-B76: its own look-up shows this work only; the running job stands on the page.
    await expect(single.first()).toContainText(title);
    await expect(single).toHaveCount(1);
    await expect(panel.locator('header [role="status"]')).toHaveText(/\/ 1$/);
    await panel.locator("header").getByRole("button", { name: "关闭", exact: true }).click();
    await openScrapePage(page);
    const rows = scrape.locator('.mp-task-row:not([data-task-id="lib-work-40"])');
    await expect(rows).toHaveCount(6);
    await expect(rows.first()).toContainText(title);
    await expect(progress).toContainText(/\/ 6/);
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B33 stop asks for the waiting results and stops at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width, 2000);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    await confirmScrapeOptions(page);
    await expect(page.getByRole("complementary", { name: "刮削预览" })).toHaveCount(0);
    const scrape = await openScrapePage(page);
    await expect(scrape.locator('.mp-task-row[data-state="matched"]').first()).toBeVisible({ timeout: 8_000 });

    const card = page.getByRole("region", { name: "查找进度" });
    await card.getByRole("button", { name: "停止", exact: true }).click();
    const confirm = page.getByRole("dialog", { name: "停止查找？" });
    await expect(confirm).toBeVisible();
    await expect(confirm).toContainText(/停止后将丢弃已查到的 \d+ 条结果，尚未写入云盘。/);
    await confirm.getByRole("button", { name: "停止", exact: true }).click();
    await expect(confirm).toHaveCount(0);
    await expect(card).toHaveCount(0);
    await expect(page.getByRole("button", { name: /^写入云盘/ })).toHaveCount(0);
    // Only the seeded unfinished write is left.
    await expect(scrape.locator(".mp-task-row")).toHaveCount(1);
    expect(runtimeErrors).toEqual([]);
  });
}
