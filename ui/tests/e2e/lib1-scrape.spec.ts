import { expect, test } from "@playwright/test";
import { backToLibrary, confirmScrapeOptions, openLibraryImport, openScrapePage } from "./helpers/library";

for (const width of [1440, 980]) {
  test(`LIB-B08/B09/B21 preview, choose, write and edit a work at ${width}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const backToWall = () => page.getByRole("navigation", { name: "面包屑" }).getByRole("button", { name: "影库", exact: true }).click();
    await button("使用 Google 登录").click();
    await button("影库").click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    const all = button("刮削全部未刮削");
    await all.click();
    await confirmScrapeOptions(page);
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    // SCT-7: many works have no panel; the page 刮削 lists them.
    await expect(panel).toHaveCount(0);
    const scrape = await openScrapePage(page);
    const card = page.getByRole("region", { name: "查找进度" });
    await expect(card.getByText("查找完成 6 / 6", { exact: true })).toBeVisible();
    const rows = scrape.locator(".mp-task-row");
    const results = scrape.locator(".mp-scrape-page-result");
    for (const label of ["2 部作品，请选择", "未找到匹配", "失败", "无封面", "+3 个标签，+1 位演员"]) {
      await expect(results.filter({ hasText: label }).first()).toBeVisible();
    }
    await expect(scrape.locator('.mp-task-row[data-state="matched"] .mp-scrape-page-result').first()).toContainText("匹配");
    await expect(scrape.getByText("云盘空间不足，1 部作品未写入", { exact: true })).toBeVisible();
    await expect(scrape.locator('[data-task-id="lib-work-40"]')).toHaveAttribute("data-state", "failed");
    await rows.last().scrollIntoViewIfNeeded();
    const box = await scrape.locator(".mp-task-list").boundingBox();
    const content = await page.locator(".mp-main-col").boundingBox();
    expect(box!.x).toBeGreaterThanOrEqual(content!.x);
    expect(box!.x + box!.width).toBeLessThanOrEqual(content!.x + content!.width + 1);
    await scrape.evaluate((node) => { const scroller = node.closest(".mp-content-scroll"); if (scroller) scroller.scrollTop = scroller.scrollHeight; });
    const last = await rows.last().boundingBox();
    expect(last!.y + last!.height).toBeLessThanOrEqual(content!.y + content!.height + 1);
    const ball = await page.locator(".mp-bubble-ball").first().boundingBox({ timeout: 1000 }).catch(() => null);
    if (ball) expect(last!.y + last!.height <= ball.y || last!.x + last!.width <= ball.x).toBeTruthy();
    await page.screenshot({ path: testInfo.outputPath("preview.png") });
    await expect(card.getByRole("checkbox", { name: "覆盖已有封面" })).not.toBeChecked();
    const ambiguous = scrape.locator('.mp-task-row[data-state="ambiguous"]').first();
    // SCT-4: three of the six can be written; the one with two versions cannot until one is chosen.
    await expect(card.getByRole("button", { name: "写入云盘（3）", exact: true })).toBeEnabled();
    const writable = scrape.locator('.mp-task-row:is([data-state="matched"], [data-state="no-cover"])');
    for (let left = 3; left > 0; left -= 1) {
      await writable.first().getByRole("button", { name: "不写入", exact: true }).click();
      await expect(writable).toHaveCount(left - 1);
    }
    await expect(card.getByRole("button", { name: "写入云盘（0）", exact: true })).toBeDisabled();
    await ambiguous.getByRole("button", { name: "选择作品", exact: true }).click();
    const candidates = page.getByRole("dialog", { name: /有 2 部作品，选哪部？/ });
    await candidates.getByRole("radio", { name: /特别版/ }).click();
    await candidates.getByRole("button", { name: "用这部" }).click();
    const commit = card.getByRole("button", { name: "写入云盘（1）", exact: true });
    await expect(commit).toBeEnabled();
    await commit.click();
    // LIB2-4 / H0-L01: the written work stays as 已写入; the seeded failed write stays unfinished.
    await expect(scrape.locator('.mp-task-row[data-state="done"]')).toHaveCount(1);
    await expect(scrape.getByRole("button", { name: "已写入 1", exact: true })).toBeVisible();
    await expect(scrape.getByText("云盘空间不足，1 部作品未写入", { exact: true })).toBeVisible();
    await backToLibrary(page);
    await all.click();
    await confirmScrapeOptions(page);
    await expect(panel).toHaveCount(0);

    await page.locator(".mp-work-poster-wall").scrollIntoViewIfNeeded();
    await page.waitForTimeout(350);
    await page.locator(".mp-work-poster-wall .mp-work-poster-card .mp-work-poster-title").first().dblclick();
    // H0-L33: 重新刮削 / 手动填番号 moved into the work page's ⋯ menu.
    await button("更多").click();
    await expect(page.getByRole("menuitem", { name: "重新刮削" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByText("写入未完成", { exact: true })).toBeVisible();
    await button("重试").click();
    await expect(page.getByText("写入未完成", { exact: true })).toBeHidden();
    await backToWall();
    await page.getByRole("button", { name: /^未刮削/ }).click();
    const wall = page.locator(".mp-work-poster-wall");
    const unscripted = wall.locator(".mp-work-poster-card").first();
    await unscripted.evaluate((node) => node.scrollIntoView({ block: "center" }));
    await unscripted.locator("button.mp-work-poster").dblclick();
    await button("更多").click();
    await page.getByRole("menuitem", { name: "手动填番号" }).click();
    await page.getByRole("textbox", { name: "手动填番号" }).fill("ABP-888");
    await button("保存").click();
    await expect(page.getByText("ABP-888", { exact: true })).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath("work.png") });
    await button("更多").click();
    await page.getByRole("menuitem", { name: "刮削", exact: true }).click();
    await expect(panel.getByText("匹配", { exact: true })).toBeVisible();
    // LIB-B76: the look-up of one work shows this work only.
    await expect(panel.locator(".mp-scrape-row")).toHaveCount(1);
    await expect(panel.locator("header [role=status]")).toHaveText("1 / 1");
    await page.screenshot({ path: testInfo.outputPath("lib-b76-one-work.png") });
    await panel.getByRole("button", { name: "取消" }).click();
    await backToWall();
    const posters = wall.locator("button.mp-work-poster");
    await posters.first().click();
    await posters.nth(1).click({ modifiers: ["Control"] });
    await expect(page.getByLabel("已选 2 部")).toBeVisible();
    await expect(button("刮削")).toBeVisible();
    // LC-81: icons only, in one row, inside the window.
    const bar = page.locator('.mp-selection-bar[data-open="true"]');
    await expect(bar.getByRole("button")).toHaveText(["", "", ""]);
    expect(await bar.getByRole("button").evaluateAll((buttons) => buttons.map((node) => node.getAttribute("aria-label")))).toEqual(["刮削", "编辑标签…", "查找字幕"]);
    await expect.poll(() => bar.evaluate((node) => node.getAnimations().length)).toBe(0);
    const place = (await bar.boundingBox())!;
    expect(place.x).toBeGreaterThanOrEqual(0);
    expect(place.x + place.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    expect(await bar.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
    await page.screenshot({ path: testInfo.outputPath("lc81-bar.png") });
    await posters.nth(1).click({ button: "right" });
    await page.getByRole("menuitem", { name: "刮削" }).click();
    await confirmScrapeOptions(page);
    // LIB-B33b: the two named works stand first; the results before them stay.
    await openScrapePage(page);
    // LIB-B71: the title counts all works of the look-up; five of them are not written.
    await expect(card.getByText("查找完成 6 / 6", { exact: true })).toBeVisible();
    await expect(scrape.locator('.mp-task-row:not([data-state="done"])')).toHaveCount(5);
    await expect(rows.nth(0)).toContainText("ABP-888");
    await expect(rows.nth(1)).toContainText("ABP-124");
  });
}
