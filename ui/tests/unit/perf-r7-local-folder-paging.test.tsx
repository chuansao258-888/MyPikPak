import { expect, it } from "vitest";
import { beginLocalRefresh, beginLoadMore, createInitialFilesState, settleFilesRequest } from "../../src/features/files/state/reducer";
import type { DriveEntry } from "../../src/features/files/state/types";

const item = (id: string): DriveEntry => ({ id, name: id, kind: "file", category: "image", sizeBytes: 1, modifiedAt: null, starred: false });
it("PERF-L06 preserves rows and selection through a paged local reconcile", () => {
  let state = createInitialFilesState("s");
  state = settleFilesRequest(state, state.inFlight!, { ok: true, data: { items: [item("a"), item("b")], nextCursor: null } }).state;
  state = { ...state, selectedIds: ["b"] };
  state = beginLocalRefresh(state);
  state = settleFilesRequest(state, state.inFlight!, { ok: true, data: { items: [item("a")], nextCursor: "lf1:1:200" } }).state;
  expect(state.items.map(x => x.id)).toEqual(["a", "b"]);
  expect(state.selectedIds).toEqual(["b"]);
  state = beginLoadMore(state);
  expect(state.inFlight?.localOnly).toBe(true);
  state = settleFilesRequest(state, state.inFlight!, { ok: true, data: { items: [item("b"), item("c")], nextCursor: null } }).state;
  expect(state.items.map(x => x.id)).toEqual(["a", "b", "c"]);
  expect(state.selectedIds).toEqual(["b"]);
});
