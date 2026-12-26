import { expect, test } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

for (const width of [1440, 980]) {
  test(`H0 library page and cards at ${width}`, async ({ page }) => {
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

    // H0-L03: the title keeps its full width at both supported sizes. SCT-7: without the
    // chip of the look-up beside it, 刮削全部未刮削 keeps its words at 980 as well.
    const title = page.locator(".mp-page-title").first();
    await expect(title).toContainText("影库");
    expect(await title.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
    const scrapeAll = page.getByRole("button", { name: "刮削全部未刮削", exact: true });
    await expect(scrapeAll).toBeVisible();
    expect((await scrapeAll.textContent())?.trim()).toBe("刮削全部未刮削");
    expect(await scrapeAll.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);

    // H0-L01 / SCT-7: the seeded failed write is named in the ··· menu, never as a dead 刮削中 chip.
    await page.getByRole("button", { name: "管理影库文件夹", exact: true }).click();
    await expect(page.getByRole("menuitem", { name: /查看未完成的写入（\d+）/ })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("button", { name: /刮削中/ })).toHaveCount(0);

    // H0-L04: the filter row sits above the shelves and stays pinned while the wall scrolls.
    const facets = page.locator(".mp-library-facets");
    await expect(facets).toBeVisible();
    // LUR2-12: 最近加入 left the wall; 继续观看 is the only shelf, and the
    // facet row still sits above it.
    const shelf = page.getByRole("region", { name: "继续观看" });
    await expect(shelf).toBeVisible();
    const [facetBox, shelfBox] = await Promise.all([facets.boundingBox(), shelf.boundingBox()]);
    expect(facetBox!.y).toBeLessThan(shelfBox!.y);
    const panel = page.getByTestId("library-content-panel");
    const panelTop = (await panel.boundingBox())!.y;
    await panel.evaluate((node) => { node.scrollTop = 400; });
    await page.waitForTimeout(200);
    const sticky = page.locator(".mp-library-sticky");
    await expect(sticky).toBeVisible();
    const stickyBox = (await sticky.boundingBox())!;
    // UI-76: the header ends where the scroller begins.
    expect(Math.abs(stickyBox.y + stickyBox.height - panelTop)).toBeLessThanOrEqual(1);
    expect(stickyBox.height).toBeGreaterThan(40);
    await expect(facets).toBeVisible();
    await expect(title).toBeVisible();
    await panel.evaluate((node) => { node.scrollTop = 0; });

    // H0-L11 / H0-L21 / H0-L12: per-segment count, sort aligned to the content
    // edge, and an entity page without the duplicate count or the bare chevron.
    const segments = page.locator(".mp-page-header-trailing .mp-segmented");
    await segments.getByRole("button", { name: "演员", exact: true }).click();
    await expect(page.locator(".mp-lib-actor-grid")).toBeVisible();
    await expect(page.locator(".mp-page-meta")).toHaveText("12 位演员");
    const sort = page.locator(width > 1120 ? ".mp-library-entity-tools .mp-sort-trigger" : ".mp-library-entity-tools .mp-sort-icon");
    await expect(sort).toBeVisible();
    const sortBox = (await sort.boundingBox())!;
    const contentRight = await panel.evaluate((node) => {
      const rect = node.getBoundingClientRect();
      return rect.left + node.clientWidth - parseFloat(getComputedStyle(node).paddingRight);
    });
    expect(Math.abs(sortBox.x + sortBox.width - contentRight)).toBeLessThanOrEqual(2);

    // H0-L34: tag rows are capped, so the count sits next to the name.
    await segments.getByRole("button", { name: "标签", exact: true }).click();
    const firstTag = page.locator(".mp-lib-tag-row").first();
    await expect(firstTag).toBeVisible();
    const nameBox = (await firstTag.locator(".mp-lib-tag-row-name").boundingBox())!;
    const countBox = (await firstTag.locator(".mp-lib-tag-row-count").boundingBox())!;
    expect(countBox.x - (nameBox.x + nameBox.width)).toBeLessThan(200);

    await segments.getByRole("button", { name: "演员", exact: true }).click();
    await page.getByRole("option", { name: /桜井みお/ }).dblclick();
    await expect(page.locator(".mp-lib-entity-header h1")).toHaveText("桜井みお");
    // LUR2-10/CONS-R15: the count row keeps its place with an &nbsp; placeholder.
    await expect(page.locator(".mp-page-meta")).toHaveText(" ");
    const crumb = page.getByRole("navigation", { name: "面包屑" });
    await expect(crumb).toContainText("影库");
    await expect(crumb).toContainText("演员");

    // H0-W2 / H0-L33: the 字幕 badge is the only subtitle marker on the card,
    // and 发行日期 / the scrape actions live where the labels say they do.
    await segments.getByRole("button", { name: "作品", exact: true }).click();
    const subtitled = page.locator('.mp-work-poster-wall .mp-work-poster-card[data-work-id="lib-work-39"]');
    await subtitled.scrollIntoViewIfNeeded();
    await expect(subtitled.locator(".mp-subtitle-badge")).toBeVisible();
    await expect(subtitled.locator(".mp-work-poster-meta")).not.toContainText("个字幕");
    await expect(subtitled.locator(".mp-work-poster-meta")).toContainText("1 个视频");

    const workCard = page.locator('.mp-work-poster-wall .mp-work-poster-card[data-work-id="lib-work-38"]');
    await workCard.scrollIntoViewIfNeeded();
    await workCard.locator("button.mp-work-poster").dblclick();
    const meta = page.getByLabel("作品元数据");
    await expect(meta).toContainText("发行日期");
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await expect(page.getByRole("menuitem", { name: "重新刮削", exact: true })).toBeVisible();
    await expect(page.getByRole("menuitem", { name: "手动填番号", exact: true })).toBeVisible();
    await page.keyboard.press("Escape");

    expect(runtimeErrors).toEqual([]);
  });
}
