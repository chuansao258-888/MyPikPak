import { expect, test, type Page } from "@playwright/test";
import path from "node:path";
import { openM4, trashNav } from "./m4-helpers";

const SHOT_DIR = path.resolve(import.meta.dirname, "../../dist/playwright/brw-b22");

type Rect = { x: number; y: number; width: number; height: number };
const overlaps = (a: Rect, b: Rect) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

function wcagRatio(color: string, against: string): number {
  const chan = (c: number) => { c /= 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
  const luma = (r: number, g: number, b: number) => 0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b);
  const rgb = color.match(/\d+/g)!.map(Number);
  const hex = against.replace("#", "");
  const bg = [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const a = luma(...rgb as [number, number, number]);
  const b = luma(...bg as [number, number, number]);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

async function setViewport(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.locator(".mp-content-scroll").evaluate((el) => { el.scrollTop = 0; });
}

async function selectViaCircles(page: Page, count: number) {
  const rows = page.getByRole("option");
  for (let i = 0; i < count; i += 1) {
    // BRW-B22a mouse-only path: the circle is revealed by the row's hover.
    const row = rows.nth(i);
    await row.hover();
    await row.getByRole("checkbox").click();
  }
  await expect(page.locator(`.mp-selection-header [aria-label="已选 ${count} 项"]`)).toBeVisible();
}

/** Measures the live selection capsule against its header row and the first visible list row. */
function measureHeader(page: Page) {
  return page.evaluate(() => {
    const rect = (el: Element) => {
      const r = el.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width, height: r.height };
    };
    const summary = document.querySelector<HTMLElement>(".mp-selection-header")!;
    const headerRow = summary.closest(".mp-content-title-row--pinned, .mp-content-title-row")!;
    const firstRow = [...document.querySelectorAll<HTMLElement>("[role=option]")]
      .map((el) => ({ el, r: el.getBoundingClientRect() }))
      .find(({ r }) => r.width > 0 && r.height > 0);
    return {
      summary: rect(summary),
      headerRow: rect(headerRow),
      firstRow: firstRow ? { x: firstRow.r.x, y: firstRow.r.y, width: firstRow.r.width, height: firstRow.r.height } : null,
    };
  });
}

for (const width of [1440, 980]) {
  for (const view of ["list", "grid"] as const) {
    test(`brw_b22 trash: mouse-only circle select, header tools coexist (${view} ${width}px)`, async ({ page }) => {
      await openM4(page);
      await setViewport(page, width);
      await trashNav(page).click();
      await page.getByRole("button", { name: view === "grid" ? "网格视图" : "列表视图" }).click();
      await expect(page.getByRole("option").first()).toBeVisible();

      await selectViaCircles(page, 3);

      // Every row owns a circle; selection mode flags the whole list (BRW-B22a).
      const rowCount = await page.getByRole("option").count();
      await expect(page.locator(".mp-selecting [role=checkbox]")).toHaveCount(rowCount);
      // BRW-B22-R1: unselected rings carry the ink-border token (>= 3:1 on light rows).
      const ringColor = await page.evaluate(() => {
        const ring = document.querySelector<HTMLElement>('.mp-selecting [role=checkbox][aria-checked="false"] .mp-select-circle-ring');
        return ring ? getComputedStyle(ring).borderTopColor : null;
      });
      expect(ringColor).toBe("rgb(89, 89, 89)");
      expect(wcagRatio(ringColor!, "#ffffff")).toBeGreaterThanOrEqual(3);

      // BRW-B22b: the capsule fits the header row and never overlaps the list.
      const geom = await measureHeader(page);
      expect(geom.summary.width).toBeGreaterThan(0);
      expect(geom.summary.y + geom.summary.height).toBeLessThanOrEqual(geom.headerRow.y + geom.headerRow.height + 1);
      if (geom.firstRow) expect(overlaps(geom.summary, geom.firstRow)).toBe(false);

      // Page tools stay available in selection mode; the view toggle keeps its place.
      // TOP-R2b (BRW-B22b restored): 清空回收站 stays while selected; selection actions are appended.
      await expect(page.getByRole("button", { name: "刷新" })).toBeVisible();
      await expect(page.getByRole("button", { name: "清空回收站", exact: true })).toBeVisible();
      await expect(page.locator(".mp-content-title-row").getByRole("button", { name: "恢复", exact: true })).toBeVisible();
      await expect(page.locator(".mp-content-title-row").getByRole("button", { name: "永久删除", exact: true })).toBeVisible();
      await expect(page.getByRole("button", { name: view === "grid" ? "网格视图" : "列表视图" }))
        .toHaveAttribute("aria-pressed", "true");

      await page.screenshot({ path: path.join(SHOT_DIR, `trash-${view}-${width}.png`) });
    });
  }
}

for (const width of [1440, 980]) {
  test(`brw_b22 files list: tile badge alignment, live hit area at rest, click selects without opening (${width}px)`, async ({ page }) => {
    await openM4(page);
    await setViewport(page, width);
    await page.getByRole("button", { name: "列表视图" }).click();
    await expect(page.getByRole("option").first()).toBeVisible();

    const row = page.getByRole("option").first();
    const tile = row.locator(".mp-selection-tile .mp-type-tile");
    const badge = row.locator(".mp-selection-tile button.mp-select-circle--badge");
    const tileBox = (await tile.boundingBox())!;
    const badgeBox = (await badge.boundingBox())!;
    // The badge covers the whole 30 px tile (hit area >= 28) with aligned edges.
    expect(badgeBox.width).toBeGreaterThanOrEqual(28);
    expect(Math.abs(badgeBox.x - tileBox.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(badgeBox.y - tileBox.y)).toBeLessThanOrEqual(1);
    expect(Math.abs(badgeBox.width - tileBox.width)).toBeLessThanOrEqual(1);

    // The control is live at rest: the unchecked ring fades, not the button.
    await page.mouse.move(5, 5);
    expect(await badge.evaluate((el) => getComputedStyle(el).opacity)).toBe("1");
    const ringOpacity = await badge.locator(".mp-select-circle-ring")
      .evaluate((el) => getComputedStyle(el).opacity);
    expect(ringOpacity).toBe("0");

    // A real Playwright click selects additively and never opens the entry.
    await badge.click();
    await expect(row).toHaveAttribute("aria-selected", "true");
    await expect(page.locator('.mp-selection-header [aria-label="已选 1 项"]')).toBeVisible();
    await expect(row.locator(".mp-file-row-name")).toBeVisible();

    // Checked dot: the 14 px ring (plus its border) overhangs the tile's bottom-right by ~4 px.
    const dotBox = (await badge.locator(".mp-select-circle-ring").boundingBox())!;
    expect(dotBox.width).toBeGreaterThanOrEqual(14);
    expect(dotBox.width).toBeLessThanOrEqual(18);
    expect(Math.abs(dotBox.x + dotBox.width - (tileBox.x + tileBox.width) - 4)).toBeLessThanOrEqual(2);
    expect(Math.abs(dotBox.y + dotBox.height - (tileBox.y + tileBox.height) - 4)).toBeLessThanOrEqual(2);

    // SEL-F1: selection mode must not light up other rows — a different unselected row's ring
    // stays hidden at rest, reveals on the badge's own hover, and sits at the same corner.
    const otherRow = page.getByRole("option").nth(1);
    const otherTile = otherRow.locator(".mp-selection-tile .mp-type-tile");
    const otherBadge = otherRow.locator(".mp-selection-tile button.mp-select-circle--badge");
    const otherRing = otherBadge.locator(".mp-select-circle-ring");
    await page.mouse.move(5, 5);
    await expect.poll(() => otherRing.evaluate((el) => getComputedStyle(el).opacity)).toBe("0");

    await otherBadge.hover();
    await expect.poll(() => otherRing.evaluate((el) => getComputedStyle(el).opacity)).toBe("1");
    const otherTileBox = (await otherTile.boundingBox())!;
    const uncheckedDotBox = (await otherRing.boundingBox())!;
    expect(uncheckedDotBox.width).toBeGreaterThanOrEqual(14);
    expect(uncheckedDotBox.width).toBeLessThanOrEqual(18);
    expect(Math.abs(uncheckedDotBox.x + uncheckedDotBox.width - (otherTileBox.x + otherTileBox.width) - 4)).toBeLessThanOrEqual(2);
    expect(Math.abs(uncheckedDotBox.y + uncheckedDotBox.height - (otherTileBox.y + otherTileBox.height) - 4)).toBeLessThanOrEqual(2);

    await page.screenshot({ path: path.join(SHOT_DIR, `files-badge-${width}.png`) });
  });
}

for (const width of [1440, 980]) {
  for (const view of ["list", "grid"] as const) {
    test(`brw_b22 files: circles select additively, summary sits in the header (${view} ${width}px)`, async ({ page }) => {
      await openM4(page);
      await setViewport(page, width);
      await page.getByRole("button", { name: view === "grid" ? "网格视图" : "列表视图" }).click();
      await expect(page.getByRole("option").first()).toBeVisible();

      await selectViaCircles(page, 3);
      // A circle re-click removes only its own item (mouse-only multi-select parity).
      const second = page.getByRole("option").nth(1);
      await second.hover();
      await second.getByRole("checkbox").click();
      await expect(page.locator('.mp-selection-header [aria-label="已选 2 项"]')).toBeVisible();
      await second.getByRole("checkbox").click();
      await expect(page.locator('.mp-selection-header [aria-label="已选 3 项"]')).toBeVisible();

      const geom = await measureHeader(page);
      expect(geom.summary.y + geom.summary.height).toBeLessThanOrEqual(geom.headerRow.y + geom.headerRow.height + 1);
      if (geom.firstRow) expect(overlaps(geom.summary, geom.firstRow)).toBe(false);
      await expect(page.getByRole("button", { name: "刷新" })).toBeVisible();

      await page.screenshot({ path: path.join(SHOT_DIR, `files-${view}-${width}.png`) });
    });
  }
}
