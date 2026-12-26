import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport, scrapeListTitles } from "./helpers/library";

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
  test(`LIB-B29/B33 early row, close, other page, back and results at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width, 2000);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel).toBeVisible();

    // LIB-B29: the first detail paints before the outcome; the row waits and cannot be written.
    const earlyRow = panel.locator(".mp-scrape-row").filter({ hasText: "桜井みお" }).first();
    await expect(earlyRow).toBeVisible({ timeout: 5_000 });
    await expect(earlyRow.getByText("查找中", { exact: true })).toBeVisible();
    await expect(earlyRow.getByText("正在匹配封面", { exact: true })).toBeVisible();
    await expect(earlyRow.getByRole("checkbox")).toBeDisabled();

    // LIB-B33: closing the panel keeps the job running.
    await panel.getByRole("button", { name: "关闭", exact: true }).click();
    await expect(panel).toHaveCount(0);

    // The job goes on while another page is shown, and the header popover reports it on return.
    await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
    await expect(page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true })).toHaveAttribute("aria-current", "page");
    await page.getByRole("navigation").getByRole("button", { name: "影库", exact: true }).click();
    const progressButton = page.getByRole("button", { name: "正在查找", exact: true });
    await expect(progressButton).toBeVisible();
    await progressButton.click();
    const popover = page.getByRole("dialog", { name: "刮削进度" });
    await expect(popover).toContainText(/正在查找 \d+ \/ 6/);
    await expect(popover).toContainText(/已匹配 \d+ 部/);
    await expect(popover).toContainText("可以关闭面板或切换页面，查找会继续");

    // LIB-B33: 查看结果 opens the panel again and loads every completed result.
    await popover.getByRole("button", { name: "查看结果", exact: true }).click();
    await expect(panel).toBeVisible();
    await expect(panel.getByText("6 / 6", { exact: true })).toBeVisible({ timeout: 20_000 });
    await expect(panel.getByText("匹配", { exact: true }).first()).toBeVisible();
    // UI-77: a finished row is 120 px and more, so at 980 not all six are rendered at once.
    expect(await scrapeListTitles(panel)).toHaveLength(6);
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B33b a single work joins a running job at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width, 5000);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel).toBeVisible();
    await expect(panel.locator('header [role="status"]')).toHaveText(/\/ 6$/);
    await panel.getByRole("button", { name: "关闭", exact: true }).click();
    await expect(panel).toHaveCount(0);

    await page.getByRole("button", { name: /^未刮削/ }).click();
    const card = page.locator(".mp-work-poster-wall .mp-work-poster-card").first();
    const title = (await card.locator(".mp-work-poster-title").textContent())?.trim() ?? "";
    await card.locator("button.mp-work-poster").dblclick();
    await page.getByRole("button", { name: "更多" }).click();
    await page.getByRole("menuitem", { name: "刮削", exact: true }).click();

    await expect(panel).toBeVisible();
    const rows = panel.locator(".mp-scrape-row");
    // LIB-B76: its own look-up shows this work only; the running job stands behind the header button.
    await expect(rows.first()).toContainText(title);
    await expect(rows).toHaveCount(1);
    await expect(panel.locator('header [role="status"]')).toHaveText(/\/ 1$/);
    await panel.locator("header").getByRole("button", { name: "关闭", exact: true }).click();
    await page.getByRole("button", { name: /^(正在查找|预览 6 部)/ }).click();
    await page.getByRole("dialog", { name: "刮削进度" }).getByRole("button", { name: "查看结果" }).click();
    await expect(rows).toHaveCount(6);
    await expect(rows.first()).toContainText(title);
    await expect(panel.locator('header [role="status"]')).toHaveText(/\/ 6$/);
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B33 stop asks for the waiting results and stops at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width, 2000);
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel).toBeVisible();
    await expect(panel.getByText("匹配", { exact: true }).first()).toBeVisible({ timeout: 8_000 });

    await panel.getByRole("button", { name: "关闭", exact: true }).click();
    const progressButton = page.getByRole("button", { name: "正在查找", exact: true });
    await expect(progressButton).toBeVisible();
    await progressButton.click();
    const popover = page.getByRole("dialog", { name: "刮削进度" });
    await popover.getByRole("button", { name: "停止", exact: true }).click();
    const confirm = page.getByRole("dialog", { name: "停止查找？" });
    await expect(confirm).toBeVisible();
    await expect(confirm).toContainText(/停止后将丢弃已查到的 \d+ 条结果，尚未写入云盘。/);
    await confirm.getByRole("button", { name: "停止", exact: true }).click();
    await expect(confirm).toHaveCount(0);
    await expect(page.getByRole("button", { name: "正在查找", exact: true })).toHaveCount(0);
    await expect(page.getByRole("dialog", { name: "刮削进度" })).toHaveCount(0);
    expect(runtimeErrors).toEqual([]);
  });
}
