import { expect, test, type Page } from "@playwright/test";

async function openWall(page: Page, width = 1440, large = false) {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1${large ? "&cinemaLarge=1" : ""}`, { timeout: 12_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await page.getByRole("button", { name: "片单", exact: true }).click();
  // ca6bbf7d (v0.6.1-beta.1): overview shelf cards open on double-click; a single click selects.
  // CONS-R14/LUB-CR-10: the selection half is asserted here, not just commented.
  const overviewCard = page.locator(".mp-collection-overview").getByRole("button", { name: /^私人影库 .*部作品/ });
  await overviewCard.click();
  await expect(overviewCard).toHaveAttribute("aria-selected", "true");
  await overviewCard.dblclick();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

async function readTrace(page: Page, parentId: string) {
  return page.evaluate((id) => ({
    calls: window.previewDriveTest!.calls.filter((call) => call.parentId === id).map((call) => call.cursor ?? null),
    pages: window.previewDriveTest!.cinemaRemotePages.filter((call) => call.parentId === id).map(({ cursor, itemCount }) => [cursor, itemCount]),
  }), parentId);
}

async function openWork(page: Page, number: number) {
  const title = `电影作品 0${number}`;
  await page.getByLabel("在片单中筛选").fill(title);
  await page.getByRole("button", { name: title, exact: true }).dblclick();
  await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
}

test("col_3a_work_open_reconcile_pages_101_and_600", async ({ page }) => {
  await openWall(page);
  for (const [number, pages] of [[3, [[null, 100], [100, 1]]], [4, [[null, 100], [100, 500], [600, 0]]]] as const) {
    const id = `col3-work-${number}`;
    expect(await readTrace(page, id)).toEqual({ calls: [], pages: [] });
    await openWork(page, number);
    await expect.poll(() => readTrace(page, id)).toEqual({ calls: [null, "lr1:preview"], pages });
    await page.getByRole("button", { name: "返回", exact: true }).click();
    await expect(page.getByRole("heading", { name: "私人影库", exact: true })).toBeVisible();
  }
});

test("col_3a_reconcile_cooldown_no_second_crawl", async ({ page }) => {
  await openWall(page);
  await openWork(page, 3);
  const id = "col3-work-3";
  const pages = [[null, 100], [100, 1]];
  await expect.poll(() => readTrace(page, id)).toEqual({ calls: [null, "lr1:preview"], pages });
  await page.getByRole("button", { name: "返回", exact: true }).click();
  await openWork(page, 3);
  await expect.poll(() => readTrace(page, id)).toEqual({ calls: [null, "lr1:preview", null], pages });
});

for (const width of [1440, 980, 1200]) {
  test.describe(`${width}px`, () => test("col_3e_wall_virtual_geometry", async ({ page }) => {
    await openWall(page, width, true);
    const wall = page.locator(".mp-work-poster-wall");
    const metrics = await wall.evaluate((element) => {
      const css = getComputedStyle(element);
      const cards = element.querySelectorAll(".mp-work-poster-card");
      const columns = css.gridTemplateColumns.split(/\s+/).length;
      const gap = parseFloat(css.rowGap);
      const columnGap = parseFloat(css.columnGap);
      const first = cards[0]!.getBoundingClientRect();
      return {
        columns, gap, columnGap, rowHeight: first.height, width: first.width,
        nextRow: cards[columns]!.getBoundingClientRect().top - first.top,
        nextColumn: cards[1]!.getBoundingClientRect().left - first.right,
        ids: Array.from(cards, (card) => (card as HTMLElement).dataset.workId),
      };
    });
    expect(metrics.width).toBeGreaterThanOrEqual(148);
    expect(metrics.gap).toBe(24);
    expect(metrics.columnGap).toBe(22);
    if (metrics.columns > 1) expect(metrics.nextColumn).toBeCloseTo(22, 0);
    const stride = metrics.rowHeight + metrics.gap;
    expect(metrics.nextRow).toBeCloseTo(stride, 0);
    const row = 9;
    const target = row * stride;
    await wall.evaluate((element, offset) => {
      const scroll = element.closest(".mp-collections-scroll")!;
      scroll.scrollTop = element.getBoundingClientRect().top - scroll.getBoundingClientRect().top + offset;
    }, target);
    await expect.poll(() => wall.evaluate((element, { stride, target, columns }) => {
      const rect = element.getBoundingClientRect();
      const padding = parseFloat(getComputedStyle(element).paddingTop);
      const firstRow = Math.round(padding / stride);
      const targetIndex = (Math.round(target / stride) - firstRow) * columns;
      const card = element.querySelectorAll(".mp-work-poster-card")[targetIndex];
      return firstRow > 0 && card ? Math.abs(card.getBoundingClientRect().top - rect.top - target) : Infinity;
    }, { stride, target, columns: metrics.columns })).toBeLessThan(1);
  }));
}

test("col_3e_wall_virtualized_over_1000", async ({ page }) => {
  await openWall(page, 1440, true);
  const cards = page.locator(".mp-work-poster-card");
  const early = await cards.first().getAttribute("data-work-id");
  expect(await cards.count()).toBeLessThan(100);
  await page.locator(".mp-collections-scroll").evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await expect(cards.first()).not.toHaveAttribute("data-work-id", early!);
  expect(await cards.count()).toBeLessThan(100);
  await expect(page.locator(".mp-work-poster-wall")).toHaveCSS("padding-bottom", "0px");
});
