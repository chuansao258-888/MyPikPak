import { describe, expect, it } from "vitest";
import { areAllSelected, getSelectedEntries } from "../../src/features/files/state/selectors";
import type { DriveEntry } from "../../src/domain/drive";

describe("OPT-P01 selection helpers", () => {
  it("opt_p01_selection_helpers_linear", () => {
    const items = Array.from({ length: 20_000 }, (_, index) => ({ id: `entry-${index}` })) as DriveEntry[];
    const selectedIds = items.map((item) => item.id);
    const started = performance.now();
    const selected = getSelectedEntries(items, selectedIds);
    const allSelected = areAllSelected(items, selectedIds);
    const elapsed = performance.now() - started;

    expect(selected).toEqual(items);
    expect(allSelected).toBe(true);
    expect(elapsed).toBeLessThan(20);
  });
});
