import { describe, expect, it } from "vitest";
import {
  beginLocalRefresh,
  createInitialFilesState,
  reinsertRestoredEntries,
} from "../../src/features/files/state/reducer";
import {
  buildRestoreRecord,
  pendingRestoreEntries,
  sameRestoreScope,
} from "../../src/features/files/state/restoreRecords";
import type { DriveEntry, FilesState } from "../../src/features/files/state/types";

const entry = (id: string, over: Partial<DriveEntry> = {}): DriveEntry => ({
  id, name: id, kind: "file", category: "other", sizeBytes: 1, modifiedAt: null, starred: false, ...over,
});

/** A ready, two-page listing: items already loaded, nextCursor still open, no request in flight. */
const twoPage = (): FilesState => {
  const base = createInitialFilesState("s");
  return {
    ...base,
    inFlight: null,
    loadStatus: "ready",
    paginationStatus: "has_more",
    nextCursor: "cursor-2",
    items: [entry("a"), entry("b"), entry("c"), entry("d")],
  };
};

// BRW-B18a: undo keeps items + loaded pages + selection and never flips to a loading state.
// The restore path uses beginLocalRefresh, not beginRetryInitial (which empties items).
describe("brw_b18a_undo_keeps_items_scroll_and_pages", () => {
  it("silent revalidation keeps items, nextCursor and selection without a loading state", () => {
    const start = { ...twoPage(), selectedIds: ["c"] };
    const next = beginLocalRefresh(start, { localOnly: false, silent: true });
    expect(next.loadStatus).not.toBe("loading");
    expect(next.items.map((item) => item.id)).toEqual(["a", "b", "c", "d"]);
    expect(next.nextCursor).toBe("cursor-2");
    expect(next.selectedIds).toEqual(["c"]);
    // The revalidation is issued with the restore's localOnly:false + silent:true + preserveVisible.
    expect(next.inFlight).toMatchObject({ localOnly: false, silent: true, preserveVisible: true, kind: "initial" });
  });

  it("reinserting restored rows does not clear the loaded pages or flip to loading", () => {
    const start = twoPage();
    const reinserted = reinsertRestoredEntries(start, [{ entry: entry("x"), snapshotIndex: 1 }]);
    const next = beginLocalRefresh(reinserted, { localOnly: false, silent: true });
    expect(next.loadStatus).not.toBe("loading");
    expect(next.items.map((item) => item.id)).toEqual(["a", "x", "b", "c", "d"]);
    expect(next.nextCursor).toBe("cursor-2");
  });
});

// BRW-B18b: same-scope restored rows go back at their snapshot index, clamped, in relative order.
describe("brw_b18b_restored_rows_reinsert_at_snapshot_index", () => {
  it("re-inserts at the pre-delete index and preserves relative order", () => {
    const start = { ...twoPage(), items: [entry("a"), entry("c"), entry("e")] };
    // b and d were removed from between the surviving rows; undo returns them to indices 1 and 3.
    const restored = pendingRestoreEntries(
      buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [
        { entry: entry("d"), snapshotIndex: 3 },
        { entry: entry("b"), snapshotIndex: 1 },
      ])!,
      new Set(["b", "d"]),
    );
    const next = reinsertRestoredEntries(start, restored);
    expect(next.items.map((item) => item.id)).toEqual(["a", "b", "c", "d", "e"]);
  });

  it("clamps a snapshot index past the current length to the end", () => {
    const start = { ...twoPage(), items: [entry("a")] };
    const next = reinsertRestoredEntries(start, [{ entry: entry("z"), snapshotIndex: 99 }]);
    expect(next.items.map((item) => item.id)).toEqual(["a", "z"]);
  });

});

// BRW-B18b: when the listing is no longer the scope that deleted the rows, nothing is inserted;
// the restore signal only triggers the silent revalidation.
describe("brw_b18b_scope_changed_only_silent_refresh", () => {
  it("scope changed: no re-insertion, only the silent refresh", () => {
    // The rows were removed in the root scope; the listing has since moved to another folder.
    const record = buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [{ entry: entry("b"), snapshotIndex: 1 }])!;
    const current = { ...twoPage(), parentId: "other-folder", restorableTrash: record };
    const scope = { sessionId: current.sessionId, parentId: current.parentId, facet: current.facet };
    const matching = current.restorableTrash && sameRestoreScope(current.restorableTrash.scope, scope)
      ? pendingRestoreEntries(current.restorableTrash, new Set(["b"]))
      : [];
    const reinserted = reinsertRestoredEntries(current, matching);
    const next = beginLocalRefresh(reinserted, { localOnly: false, silent: true });
    expect(next.items.map((item) => item.id)).toEqual(["a", "b", "c", "d"]); // unchanged, "b" not inserted
    expect(next.inFlight).toMatchObject({ localOnly: false, silent: true }); // but revalidated
  });
});

// BRW-B18e: only items that actually succeeded are restored; failed/unknown never come back.
describe("brw_b18e_failed_items_not_reinserted", () => {
  it("re-inserts only the succeeded ids from the record", () => {
    const record = buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [
      { entry: entry("ok"), snapshotIndex: 0 },
      { entry: entry("bad"), snapshotIndex: 1 },
    ])!;
    const restored = pendingRestoreEntries(record, new Set(["ok"]));
    const next = reinsertRestoredEntries({ ...twoPage(), items: [] }, restored);
    expect(next.items.map((item) => item.id)).toEqual(["ok"]);
  });
});
