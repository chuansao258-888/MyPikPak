import { expect, test } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

for (const width of [1440, 980]) {
  test(`lib1 home and import flow at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
    expect(runtimeErrors).toEqual([]);
    const panel = page.getByTestId("library-content-panel");
    await expect(panel).toBeVisible();
    expect(await panel.evaluate((node) => Boolean(node.closest(".mp-workspace-content, .mp-content-shell, main")))).toBe(true);
    // UI-76: the header stands above the scroller, at its whole width.
    const edges = await panel.evaluate((node) => {
      const header = node.closest(".mp-library-page")!.querySelector<HTMLElement>(".mp-sticky-page-header")!.getBoundingClientRect();
      const left = node.getBoundingClientRect().left + node.clientLeft;
      return { left: header.left - left, right: node.getBoundingClientRect().right - header.right, overflow: node.scrollWidth - node.clientWidth };
    });
    expect(Math.abs(edges.left)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(edges.right)).toBeLessThanOrEqual(0.5);
    expect(edges.overflow).toBe(0);
    const topBar = page.locator(".mp-topbar").first();
    await panel.evaluate((node) => { node.scrollTop = node.scrollHeight; });
    if (await topBar.count()) {
      const [top, content] = await Promise.all([topBar.boundingBox(), panel.boundingBox()]);
      expect(content!.y).toBeGreaterThanOrEqual(top!.y + top!.height - 1);
    }
    const content = page.locator(".mp-library-content");
    await expect(content.getByRole("button", { name: /从云盘导入/ })).toBeVisible();
    const centers = await page.locator(".mp-library-landing, .mp-library-content").evaluateAll((nodes) => nodes.map((node) => {
      const rect = node.getBoundingClientRect(); return rect.top + rect.height / 2;
    }));
    expect(Math.abs(centers[0]! - centers[1]!)).toBeLessThanOrEqual(8);

    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
    await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    await expect(page.getByText("正在识别作品…")).toBeVisible();
    await expect(page.getByText("发现 40 部作品")).toBeVisible();
    await expect(page.getByText("40 部作品", { exact: true })).toBeVisible();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
    await expect(page.locator(".mp-work-poster-card img").first()).toBeVisible();
    const segments = page.locator(".mp-page-header-trailing .mp-segmented");
    const [segmentBox, contentBox] = await Promise.all([segments.boundingBox(), panel.boundingBox()]);
    expect(segmentBox!.width).toBeLessThan(contentBox!.width - 80);
    expect(await page.locator(width > 1120 ? ".mp-library-facets .mp-sort-trigger" : ".mp-library-facets .mp-sort-icon").boundingBox()).toBeTruthy();

    await openLibraryImport(page, width);
    const existing = page.getByRole("button", { name: "影库示例 A 已在影库中" });
    await expect(existing).toBeDisabled();
    await page.getByRole("button", { name: "取消", exact: true }).click();

    await page.getByRole("button", { name: /^未刮削/ }).click();
    await expect(page.locator(".mp-work-poster-card")).toHaveCount(6);
    await page.locator(".mp-library-sticky").getByRole("button", { name: /^全部/ }).click();
    const sort = page.locator(width > 1120 ? ".mp-library-facets .mp-sort-trigger" : ".mp-library-facets .mp-sort-icon");
    await sort.click(); await page.getByRole("menuitemradio", { name: "番号", exact: true }).click();
    if (width > 1120) await expect(sort).toContainText("番号");
    else await expect(sort).toHaveAttribute("aria-expanded", "false");

    const wallLocator = page.locator(".mp-work-poster-wall");
    await wallLocator.scrollIntoViewIfNeeded();
    // The wall is virtualised: let the trailing scroll frame settle before the
    // first rendered id is captured (H0-L04/L05 changed the rows above the wall).
    await page.waitForTimeout(350);
    const cards = wallLocator.locator(".mp-work-poster-card");
    const firstId = await cards.first().getAttribute("data-work-id");
    const firstCard = wallLocator.locator(`.mp-work-poster-card[data-work-id="${firstId}"]`);
    await firstCard.locator("button.mp-work-poster").click();
    await panel.evaluate((node) => { node.scrollTop = node.scrollHeight; });
    await page.waitForTimeout(350);
    const lastId = await wallLocator.locator(".mp-work-poster-card").last().getAttribute("data-work-id");
    const lastCard = wallLocator.locator(`.mp-work-poster-card[data-work-id="${lastId}"]`);
    await lastCard.locator("button.mp-work-poster").evaluate((button) => button.dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true })));
    await expect(lastCard).toHaveAttribute("aria-selected", "true");
    const wall = await wallLocator.boundingBox();
    await panel.evaluate((node) => { node.scrollTop = 0; });
    await page.waitForTimeout(350);
    await expect(firstCard).toHaveAttribute("aria-selected", "true");
    const firstFrame = await firstCard.locator(".mp-work-poster-frame").boundingBox();
    expect(firstFrame!.x).toBeGreaterThanOrEqual(wall!.x);
    expect(firstFrame!.x + firstFrame!.width).toBeLessThanOrEqual(wall!.x + wall!.width);
    await panel.evaluate((node) => { node.scrollTop = node.scrollHeight; });
    await page.waitForTimeout(350);
    await expect(lastCard).toHaveAttribute("aria-selected", "true");
    const lastFrame = await lastCard.locator(".mp-work-poster-frame").boundingBox();
    expect(lastFrame!.x).toBeGreaterThanOrEqual(wall!.x);
    expect(lastFrame!.x + lastFrame!.width).toBeLessThanOrEqual(wall!.x + wall!.width);

    await panel.evaluate((node) => { node.scrollTop = 0; });
    await page.waitForTimeout(350);

    // LIB-B07: two-column work hero — first-viewport coverage at 1440×900, side-by-side at 980×720.
    const b07Card = wallLocator.locator('.mp-work-poster-card[data-work-id="lib-work-05"]');
    await b07Card.scrollIntoViewIfNeeded();
    await b07Card.locator(".mp-work-poster-title").dblclick();
    await expect(page.locator(".mp-library-sticky").getByRole("navigation", { name: "面包屑" }).getByRole("button", { name: "影库", exact: true })).toBeVisible();
    const b07Cover = await panel.locator(".mp-work-cover").boundingBox();
    const b07Title = await panel.locator(".mp-work-heading h1").boundingBox();
    expect(b07Cover).not.toBeNull();
    expect(b07Title).not.toBeNull();
    const b07ViewportHeight = width === 980 ? 720 : 900;
    if (width === 1440) {
      const reels = panel.locator(".mp-work-reel");
      await expect(reels).toHaveCount(3);
      // UI-83 f: with every detail and room between the rows, two of the three videos stand on the first screen.
      const secondReel = await reels.nth(1).boundingBox();
      for (const box of [b07Cover!, b07Title!, secondReel!]) expect(box!.y + box!.height).toBeLessThanOrEqual(b07ViewportHeight);
      // the right column aligns to the cover top
      expect(Math.abs(b07Title!.y - b07Cover!.y)).toBeLessThanOrEqual(24);
    } else {
      expect(b07Title!.x).toBeGreaterThanOrEqual(b07Cover!.x + b07Cover!.width - 1);
      expect(b07Cover!.y).toBeLessThanOrEqual(b07ViewportHeight);
    }
    await page.locator(".mp-library-sticky").getByRole("navigation", { name: "面包屑" }).getByRole("button", { name: "影库", exact: true }).click();
    await page.waitForTimeout(350);

    await firstCard.locator(".mp-work-poster-title").dblclick();
    const backToWall = page.locator(".mp-library-sticky").getByRole("navigation", { name: "面包屑" }).getByRole("button", { name: "影库", exact: true });
    await expect(backToWall).toBeVisible();
    await backToWall.click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: /显示片单树/ }).click();
    await expect(page.getByRole("tree", { name: "片单树" })).toBeVisible();
    await expect(page.getByRole("treeitem", { name: "预览片单" })).toBeVisible();
    await page.getByRole("treeitem", { name: "预览片单" }).getByRole("button", { name: "预览片单", exact: true }).click();
    await expect(page.locator(".mp-work-poster-card").last()).toBeVisible();
  });
}

test("library title row and the sidebar count fit the narrowest windows", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 720 });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  const panel = page.getByTestId("library-content-panel");
  await expect(panel.getByRole("button", { name: /从云盘导入/ })).toBeVisible();
  // The last title-row tool stays inside the header.
  for (const box of [panel, page.locator(".mp-library-sticky")]) {
    expect(await box.evaluate((node) => node.scrollWidth - node.clientWidth)).toBe(0);
  }

  await page.goto("/?scenario=transfer-mixed&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  const transfers = page.locator(".mp-nav-item", { has: page.locator(".mp-nav-badge") });
  await expect(transfers).toHaveCount(1);
  const icon = await transfers.locator("svg").first().boundingBox();
  const item = await transfers.boundingBox();
  expect(icon!.width).toBeCloseTo(20, 0);
  expect(Math.abs(icon!.x + icon!.width / 2 - (item!.x + item!.width / 2))).toBeLessThanOrEqual(1);
});
