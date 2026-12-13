import { expect, test } from "@playwright/test";

for (const width of [1440, 980]) {
  test(`lib1 home and import flow at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
    const content = page.locator(".mp-library-content");
    await expect(content.getByRole("button", { name: /从云盘导入/ })).toBeVisible();
    const centers = await page.locator(".mp-library-empty, .mp-library-content").evaluateAll((nodes) => nodes.map((node) => {
      const rect = node.getBoundingClientRect(); return rect.top + rect.height / 2;
    }));
    expect(Math.abs(centers[0]! - centers[1]!)).toBeLessThanOrEqual(8);

    await page.getByRole("button", { name: "导入…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
    await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    await expect(page.getByText("发现 40 部作品")).toBeVisible();
    await expect(page.getByText("40 部作品", { exact: true })).toBeVisible();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();

    await page.getByRole("button", { name: "导入…", exact: true }).click();
    const existing = page.getByRole("button", { name: "影库示例 A 已在影库中" });
    await expect(existing).toBeDisabled();
    await page.getByRole("button", { name: "取消", exact: true }).click();

    await page.getByRole("button", { name: "未刮削", exact: true }).click();
    await expect(page.locator(".mp-work-poster-card")).toHaveCount(12);
    await page.getByRole("button", { name: "全部", exact: true }).click();
    const sort = page.getByRole("combobox", { name: "排序" });
    await sort.click(); await page.getByRole("option", { name: "番号", exact: true }).click();
    await expect(sort).toContainText("番号");

    const cards = page.locator(".mp-work-poster-wall .mp-work-poster-card");
    await cards.first().locator("button.mp-work-poster").focus();
    await page.keyboard.press("Space");
    await cards.last().locator("button.mp-work-poster").focus();
    await page.keyboard.press("Control+Space");
    await expect(cards.first()).toHaveAttribute("aria-selected", "true");
    await expect(cards.last()).toHaveAttribute("aria-selected", "true");
    const ringBounds = await Promise.all([cards.first(), cards.last()].map((card) => card.locator(".mp-work-poster-frame").boundingBox()));
    const wall = await page.locator(".mp-work-poster-wall").boundingBox();
    expect(ringBounds[0]!.x).toBeGreaterThanOrEqual(wall!.x); expect(ringBounds[1]!.x + ringBounds[1]!.width).toBeLessThanOrEqual(wall!.x + wall!.width);

    await cards.first().locator(".mp-work-poster-title").dblclick();
    await expect(page.getByRole("button", { name: "返回作品" })).toBeVisible();
    await page.getByRole("button", { name: "返回作品" }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: "显示合集树（Ctrl+Shift+B）" }).click();
    await expect(page.getByRole("tree", { name: "合集树" })).toBeVisible();
    await expect(page.getByRole("treeitem", { name: "预览片单" })).toBeVisible();
    await page.getByRole("treeitem", { name: "预览片单" }).getByRole("button", { name: "预览片单", exact: true }).click();
    await expect(page.locator(".mp-work-poster-card").last()).toBeVisible();
  });
}
