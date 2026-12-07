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
});
