import { expect, test } from "@playwright/test";
import { openLibraryImport, revealInScrapeList } from "./helpers/library";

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
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel.getByText("6 / 6")).toBeVisible();
    for (const label of ["匹配", "待选", "未找到匹配", "失败", "无官方封面", "写入未完成", "+3 个标签，+1 位演员"]) {
      const shown = panel.getByText(label, { exact: true }).first();
      await revealInScrapeList(panel, shown);
      await expect(shown).toBeVisible();
    }
    const box = await panel.boundingBox();
    const content = await page.getByTestId("library-content-panel").boundingBox();
    expect(box!.x).toBeGreaterThanOrEqual(content!.x);
    expect(box!.x + box!.width).toBeLessThanOrEqual(content!.x + content!.width + 1);
    expect(box!.y + box!.height).toBeLessThanOrEqual(content!.y + content!.height + 1);
    const ball = await page.locator(".mp-bubble-ball").first().boundingBox({ timeout: 1000 }).catch(() => null);
    if (ball) expect(box!.y + box!.height <= ball.y || box!.x + box!.width <= ball.x).toBeTruthy();
    await page.screenshot({ path: testInfo.outputPath("preview.png") });
    await expect(panel.getByRole("checkbox", { name: "覆盖已有封面" })).not.toBeChecked();
    const ambiguous = panel.getByRole("listitem").filter({ hasText: "待选" }).first();
    await revealInScrapeList(panel, ambiguous);
    await expect(ambiguous.getByRole("checkbox")).toBeDisabled();
    await panel.getByText("全选", { exact: true }).click();
    const commit = panel.getByRole("button", { name: "写入云盘" });
    await expect(commit).toBeDisabled();
    // H0 L16: the drawer starts below the header, so the ambiguous row can sit
    // below the list fold; reveal it before opening its select (any scroll
    // closes an open Select, so let this one settle first).
    await ambiguous.scrollIntoViewIfNeeded();
    await page.waitForTimeout(150);
    await ambiguous.getByRole("combobox").click();
    await page.getByRole("option", { name: /特别版/ }).click();
    await expect(commit).toBeEnabled();
    await commit.click();
    // LIB2-4: the panel collapses at once; the committed batch reports in the header entry.
    // H0-L01: the batch is already terminal, so the only remaining write is the
    // seeded failed op — the chip says 写入未完成, never a dead 刮削中.
    await expect(panel).toBeHidden();
    await expect(page.getByRole("button", { name: /写入未完成 \d+/ })).toBeVisible();
    await all.click();
    await panel.getByRole("button", { name: "取消" }).click();
    await expect(panel).toBeHidden();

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
    // UI-86: names stand on the bar, in one row, inside the window.
    const bar = page.locator('.mp-selection-bar[data-open="true"]');
    await expect(bar.getByRole("button")).toHaveText(["刮削", "编辑标签…", "查找字幕"]);
    await expect.poll(() => bar.evaluate((node) => node.getAnimations().length)).toBe(0);
    const place = (await bar.boundingBox())!;
    expect(place.x).toBeGreaterThanOrEqual(0);
    expect(place.x + place.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    expect(await bar.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
    await page.screenshot({ path: testInfo.outputPath("ui86-bar.png") });
    await posters.nth(1).click({ button: "right" });
    await page.getByRole("menuitem", { name: "刮削" }).click();
    // LIB-B33b: the two named works stand first; the results before them stay. LIB-B76: the title counts the five that wait, not the written one.
    await expect(panel.getByText("5 / 5")).toBeVisible();
    await expect(panel.getByRole("listitem").nth(0)).toContainText("ABP-888");
    await expect(panel.getByRole("listitem").nth(1)).toContainText("ABP-124");
  });
}
