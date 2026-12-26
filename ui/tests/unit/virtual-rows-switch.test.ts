import { describe, expect, it } from "vitest";
import { computeVirtualWindow } from "../../src/components/useVirtualRows";

describe("computeVirtualWindow layout-switch clamping", () => {
  it("clamps stale scrollTop past new list height so bottom rows render immediately", () => {
    const scrollContainer = document.createElement("div");
    Object.defineProperty(scrollContainer, "clientHeight", { value: 700 });
    Object.defineProperty(scrollContainer, "scrollTop", { value: 9000 });
    scrollContainer.getBoundingClientRect = () => new DOMRect(0, 100, 1000, 700);

    const listEl = document.createElement("div");
    // Simulate scrollTop=9000 from a taller 2-column grid before browser clamps it
    listEl.getBoundingClientRect = () => new DOMRect(0, 100 - 9000, 1000, 5600);

    const win = computeVirtualWindow(100, "list", null, listEl, scrollContainer, {
      metrics: { columns: 1, rowHeight: 56, rowGap: 0 },
    });

    // Total list height is 5600px, viewport is 700px -> clamped maxTop = 4900px (row 87..99).
    expect(win.visibleEndRow).toBe(99);
    expect(win.visibleStartRow).toBeLessThanOrEqual(87);
    expect(win.endRow - win.startRow + 1).toBeGreaterThanOrEqual(13);
  });

  it("ui81_what_stands_above_the_list_takes_its_part_of_the_viewport", () => {
    const scrollContainer = document.createElement("div");
    Object.defineProperty(scrollContainer, "clientHeight", { value: 400 });
    scrollContainer.getBoundingClientRect = () => new DOMRect(0, 100, 400, 400);
    const listEl = document.createElement("div");
    const lastVisible = (listTop: number) => {
      listEl.getBoundingClientRect = () => new DOMRect(0, listTop, 400, 1000);
      return computeVirtualWindow(10, "list", null, listEl, scrollContainer, { metrics: { columns: 1, rowHeight: 100, rowGap: 0 } }).visibleEndRow;
    };
    expect(lastVisible(100), "no offset: four rows").toBe(3);
    expect(lastVisible(250), "a card of 150 px above: two and a half rows").toBe(2);
    expect(lastVisible(-50), "scrolled past the card").toBe(5);
    expect(lastVisible(-500), "at the end").toBe(9);
    // UI-84 (R2-05): its top lies below the viewport.
    expect(lastVisible(500), "only the card is on screen").toBe(-1);
    expect(lastVisible(900), "far below").toBe(-1);
  });

  it("ui84_rows_still_fill_the_viewport_when_a_block_above_goes_without_a_new_measure", () => {
    const scrollContainer = document.createElement("div");
    Object.defineProperty(scrollContainer, "clientHeight", { value: 400 });
    scrollContainer.getBoundingClientRect = () => new DOMRect(0, 100, 400, 400);
    const listEl = document.createElement("div");
    for (const viewMode of ["list", "grid"] as const) {
      const windowAt = (listTop: number) => {
        listEl.getBoundingClientRect = () => new DOMRect(0, listTop, 400, 4000);
        return computeVirtualWindow(40, viewMode, null, listEl, scrollContainer, { metrics: { columns: 1, rowHeight: 100, rowGap: 0 } });
      };
      const alone = windowAt(100);
      for (const block of [150, 350, 900]) {
        const { startRow, endRow } = windowAt(100 + block);
        expect([startRow, endRow], `${viewMode}, a block of ${block} px above`).toEqual([alone.startRow, alone.endRow]);
        expect((endRow + 1) * 100).toBeGreaterThanOrEqual(400);
      }
    }
  });
});
