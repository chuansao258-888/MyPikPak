import { mkdirSync } from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openM6, sharesNav } from "./m6-helpers";

// GATE-B1 / FB-17: every visible column's header and cell edges agree within 1 px.
const SIZES = [
  { width: 1440, height: 900, tag: "1440x900" },
  { width: 980, height: 720, tag: "980x720" },
] as const;

const shotDir = path.resolve(import.meta.dirname, "../../../.shots/wave-b");

async function openMixedShares(page: Page, size: (typeof SIZES)[number]) {
  await openM6(page, "parity");
  await page.setViewportSize({ width: size.width, height: size.height });
  await sharesNav(page).click();
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("row").first()).toBeVisible();
  return table;
}

async function openRowMenu(page: Page, name: string) {
  const row = page.getByRole("table", { name: "分享列表" }).getByRole("row").filter({ hasText: name });
  await row.hover();
  await row.getByRole("button", { name: `更多操作 ${name}` }).click();
  const menu = page.getByRole("menu", { name: "分享操作" });
  await expect(menu).toBeVisible();
  return menu;
}

async function closeMenu(page: Page) {
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu", { name: "分享操作" })).toHaveCount(0);
}

test("shares_table_alignment_th_td_edges_within_1px_and_menu_screenshots", async ({ page }) => {
  mkdirSync(shotDir, { recursive: true });
  for (const size of SIZES) {
    const table = await openMixedShares(page, size);
    const rows = table.getByRole("row");
    const alignment = await table.evaluate((node) => {
      const headers = [...node.querySelectorAll<HTMLElement>("thead th")];
      const bodyRows = [...node.querySelectorAll<HTMLElement>("tbody tr")];
      const visible = headers
        .map((header, index) => ({ index, header }))
        .filter(({ header }) => getComputedStyle(header).display !== "none" && header.getBoundingClientRect().width > 0);
      const samples: {
        column: string;
        row: number;
        leftDelta: number;
        rightDelta: number;
        headerAlign: string;
        cellAlign: string;
      }[] = [];
      bodyRows.forEach((row, rowIndex) => {
        const cells = [...row.children] as HTMLElement[];
        for (const { index, header } of visible) {
          const cell = cells[index];
          if (!cell || getComputedStyle(cell).display === "none") continue;
          const h = header.getBoundingClientRect();
          const c = cell.getBoundingClientRect();
          samples.push({
            column: header.textContent?.trim() || "操作",
            row: rowIndex,
            leftDelta: Math.abs(h.left - c.left),
            rightDelta: Math.abs(h.right - c.right),
            headerAlign: getComputedStyle(header).textAlign,
            cellAlign: getComputedStyle(cell).textAlign,
          });
        }
      });
      return { visibleCount: visible.length, samples };
    });
    expect(alignment.visibleCount, `visible columns at ${size.tag}`).toBeGreaterThanOrEqual(7);
    for (const sample of alignment.samples) {
      expect(sample.leftDelta, `${sample.column} left edge at ${size.tag}`).toBeLessThanOrEqual(1);
      expect(sample.rightDelta, `${sample.column} right edge at ${size.tag}`).toBeLessThanOrEqual(1);
      expect(sample.cellAlign, `${sample.column} alignment at ${size.tag}`).toBe(sample.headerAlign);
    }
    expect(await rows.count()).toBe(8);

    // Nothing inside the table card may overflow it, and the long status text stays
    // inside its own cell (truncated through the shared Truncate).
    const containment = await table.evaluate((node) => {
      const wrap = node.closest<HTMLElement>(".mp-share-table-wrap")!;
      const cardRight = wrap.getBoundingClientRect().right;
      const bodyRows = [...node.querySelectorAll<HTMLElement>("tbody tr")];
      return bodyRows.map((row, rowIndex) => {
        const cells = ([...row.children] as HTMLElement[])
          .filter((cell) => getComputedStyle(cell).display !== "none");
        const statusCell = row.querySelector<HTMLElement>(".mp-share-status")?.closest<HTMLElement>("td") ?? null;
        const statusText = row.querySelector<HTMLElement>(".mp-share-status-text");
        return {
          rowIndex,
          cellRights: cells.map((cell) => cell.getBoundingClientRect().right),
          cardRight,
          statusCellRight: statusCell?.getBoundingClientRect().right ?? null,
          statusTextRight: statusText?.getBoundingClientRect().right ?? null,
        };
      });
    });
    for (const row of containment) {
      for (const right of row.cellRights) {
        expect(right, `row ${row.rowIndex} cell right edge at ${size.tag}`).toBeLessThanOrEqual(row.cardRight + 0.5);
      }
      expect(row.statusCellRight, `row ${row.rowIndex} status cell at ${size.tag}`).not.toBeNull();
      expect(row.statusTextRight, `row ${row.rowIndex} status text at ${size.tag}`).not.toBeNull();
      expect(row.statusTextRight!, `row ${row.rowIndex} status text right edge at ${size.tag}`)
        .toBeLessThanOrEqual(row.statusCellRight! + 0.5);
    }

    await page.screenshot({ path: path.join(shotDir, `shares-mixed-${size.tag}.png`) });

    const longStatusRow = table.getByRole("row").filter({ hasText: "夏季归档" });
    const longStatusText = longStatusRow.locator(".mp-share-status-text");
    await expect(longStatusText).toHaveAttribute("title", "该分享可能涉及有害或极端内容，无法访问");
    await expect(longStatusText).toHaveCSS("text-overflow", "ellipsis");
    expect(await longStatusText.evaluate((node) => node.scrollWidth > node.clientWidth),
      `long status is ellipsis-truncated at ${size.tag}`).toBe(true);
    await longStatusRow.hover();
    const longStatusAction = longStatusRow.getByRole("button", { name: "更多操作 夏季归档" });
    await expect.poll(() => longStatusAction.evaluate((node) => getComputedStyle(node).opacity)).toBe("1");
    const hoverGeometry = await table.evaluate((node) => {
      const wrap = node.closest<HTMLElement>(".mp-share-table-wrap")!;
      const row = [...node.querySelectorAll<HTMLElement>("tbody tr")]
        .find((candidate) => candidate.textContent?.includes("夏季归档"))!;
      const action = row.querySelector<HTMLElement>(".mp-share-row-action")!;
      const statusCell = row.querySelector<HTMLElement>(".mp-share-status")!.closest<HTMLElement>("td")!;
      const a = action.getBoundingClientRect();
      const c = statusCell.getBoundingClientRect();
      return {
        intersects: a.left < c.right && a.right > c.left && a.top < c.bottom && a.bottom > c.top,
        actionRight: a.right,
        cardRight: wrap.getBoundingClientRect().right,
      };
    });
    expect(hoverGeometry.intersects, `row action overlaps status cell at ${size.tag}`).toBe(false);
    expect(hoverGeometry.actionRight, `row action right edge at ${size.tag}`)
      .toBeLessThanOrEqual(hoverGeometry.cardRight + 0.5);
    await page.screenshot({ path: path.join(shotDir, `shares-hover-long-status-${size.tag}.png`) });

    const activeMenu = await openRowMenu(page, "海边日记.mp4");
    await expect(activeMenu.getByRole("menuitem", { name: "复制链接" })).toBeEnabled();
    await expect(activeMenu.getByRole("menuitem", { name: "取消分享" })).toBeEnabled();
    await page.screenshot({ path: path.join(shotDir, `shares-menu-active-${size.tag}.png`) });
    await closeMenu(page);

    const deletedMenu = await openRowMenu(page, "配乐参考.zip");
    await expect(deletedMenu.getByRole("menuitem", { name: "复制链接" })).toHaveCount(0);
    await expect(deletedMenu.getByRole("menuitem", { name: "取消分享" })).toBeEnabled();
    await page.screenshot({ path: path.join(shotDir, `shares-menu-deleted-${size.tag}.png`) });
    await closeMenu(page);
  }
});
