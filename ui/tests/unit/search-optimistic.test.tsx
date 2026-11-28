import { expect, it } from "vitest";
import { beginOptimisticFilesOperation, createInitialFilesState, rollbackOptimisticFilesOperation } from "../../src/features/files/state/reducer";
import type { DriveEntry } from "../../src/features/files";

it("BRW-B13 search overlay removes a trash hit through a re-query and restores it on rejection", () => {
  const hit: DriveEntry = { id: "hit", name: "海边日记", kind: "file", category: "video", sizeBytes: 1, modifiedAt: null, starred: false };
  let state = { ...createInitialFilesState("s"), items: [hit] };
  state = beginOptimisticFilesOperation(state, "trash-hit", { id: "trash-hit", kind: "remove", entry: hit });
  expect(state.items).toHaveLength(0);
  expect(rollbackOptimisticFilesOperation(state, ["trash-hit"]).items).toEqual([hit]);
});
