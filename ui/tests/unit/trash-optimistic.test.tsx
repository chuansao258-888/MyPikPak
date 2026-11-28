import { expect, it } from "vitest";
import { createInitialTrashState, removeTrashEntries, restoreTrashEntries } from "../../src/features/trash/state/reducer";
import type { TrashEntry } from "../../src/features/trash";

const item = (id: string, name: string): TrashEntry => ({ id, name, kind: "file", category: "doc", sizeBytes: 1, deletedAt: null, originalParentId: null, originalPathLabel: "根目录", retentionLabel: null });

it("BRW-B13 trash restore/delete depart immediately and failed rows return in original non-name order", () => {
  const z = item("z", "Z"); const a = item("a", "A"); const m = item("m", "M");
  const state = { ...createInitialTrashState("s"), items: [z, a, m], selectedIds: [z.id, m.id] };
  const departed = removeTrashEntries(state, [z.id, m.id]);
  expect(departed.items).toEqual([a]);
  expect(restoreTrashEntries(departed, [{ ...z, optimisticIndex: 0 }, { ...m, optimisticIndex: 2 }]).items.map((x) => x.id)).toEqual(["z", "a", "m"]);
});
