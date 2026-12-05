import { describe, expect, it } from "vitest";
import { areAllSelected, getSelectedEntries } from "../../src/features/files/state/selectors";
import type { DriveEntry } from "../../src/domain/drive";

describe("OPT-P01 selection helpers", () => {
  it("opt_p01_selection_helpers_linear", () => {
    const items = Array.from({ length: 20_000 }, (_, index) => ({ id: `entry-${index}` })) as DriveEntry[];
    const selectedIds = items.map((item) => item.id);
    const selected = getSelectedEntries(items, selectedIds);
    const allSelected = areAllSelected(items, selectedIds);
    // Best of 5 so CPU contention (parallel builds) cannot fail it; the quadratic version took ~1 s.
    let best = Infinity;
    for (let run = 0; run < 5; run += 1) {
      const started = performance.now();
      getSelectedEntries(items, selectedIds);
      areAllSelected(items, selectedIds);
      best = Math.min(best, performance.now() - started);
    }

    expect(selected).toEqual(items);
    expect(allSelected).toBe(true);
    expect(best).toBeLessThan(50);
  });
});
