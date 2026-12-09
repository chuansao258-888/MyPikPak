import { describe, expect, it } from "vitest";
import {
  beginLocalRefresh,
  createInitialFilesState,
  markRestoredEntries,
  reinsertRestoredEntries,
  settleFilesRequest,
} from "../../src/features/files/state/reducer";
import {
  buildRestoreRecord,
  mergeRestoreRecord,
  pendingRestoreEntries,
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
    const next = beginLocalRefresh(start, { localOnly: false, silent: true, keepTailPages: true });
    expect(next.loadStatus).not.toBe("loading");
    expect(next.items.map((item) => item.id)).toEqual(["a", "b", "c", "d"]);
    expect(next.nextCursor).toBe("cursor-2");
    expect(next.selectedIds).toEqual(["c"]);
    // The revalidation is issued with the restore's localOnly:false + silent:true + preserveVisible
    // + keepTailPages (BRW-B18-R2: its settle must not collapse loaded pages).
    expect(next.inFlight).toMatchObject({ localOnly: false, silent: true, preserveVisible: true, kind: "initial", keepTailPages: true });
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

// BRW-B18-R2 (adversarial review): a restore revalidation's settle merges the response into the
// loaded pages instead of replacing them. In-range rows the server dropped are removed; rows past
// the response's coverage (the response still has a nextCursor) stay in order with the current
// cursor, so a fully-browsed folder never collapses to page one.
describe("brw_b18a_revalidation_keeps_tail_pages", () => {
  const six = (): FilesState => ({
    ...twoPage(),
    items: [entry("a"), entry("b"), entry("c"), entry("d"), entry("e"), entry("f")],
    nextCursor: null,
    paginationStatus: "exhausted",
    selectedIds: ["b"],
  });

  const pageOneSettle = (state: FilesState, keepTailPages: boolean) => {
    const refreshed = beginLocalRefresh(state, { localOnly: false, silent: true, keepTailPages });
    return settleFilesRequest(refreshed, refreshed.inFlight!, {
      ok: true,
      data: { items: [entry("a"), entry("b"), entry("d"), entry("e")], nextCursor: "4" },
    }).state;
  };

  it("keeps beyond-coverage tail rows and drops only the in-range removal", () => {
    const settled = pageOneSettle(six(), true);
    expect(settled.items.map((item) => item.id)).toEqual(["a", "b", "d", "e", "f"]);
    expect(settled.nextCursor).toBeNull();
    expect(settled.paginationStatus).toBe("exhausted");
    expect(settled.selectedIds).toEqual(["b"]);
    expect(settled.inFlight).toBeNull();
  });

  it("without keepTailPages the settle still follows the response alone", () => {
    const settled = pageOneSettle(six(), false);
    expect(settled.items.map((item) => item.id)).toEqual(["a", "b", "d", "e"]);
    expect(settled.nextCursor).toBe("4");
    expect(settled.paginationStatus).toBe("has_more");
  });

  it("a response covering everything (no nextCursor) drops every server-side removal", () => {
    const refreshed = beginLocalRefresh(six(), { localOnly: false, silent: true, keepTailPages: true });
    const settled = settleFilesRequest(refreshed, refreshed.inFlight!, {
      ok: true,
      data: { items: [entry("a"), entry("b")], nextCursor: null },
    }).state;
    expect(settled.items.map((item) => item.id)).toEqual(["a", "b"]);
  });
});

// BRW-B18-R4/R5 (adversarial review): the restore record outlives non-trash batches, a retry
// merges into the same-scope record, and a completed restore claims its ids permanently.
describe("brw_b18_restore_record_claims_and_merge", () => {
  it("buildRestoreRecord starts with no claims; claimed ids are never re-inserted again", () => {
    const record = buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [
      { entry: entry("b"), snapshotIndex: 1 },
    ])!;
    expect(record.restoredIds).toEqual([]);
    const claimed = { ...record, restoredIds: ["b"] };
    expect(pendingRestoreEntries(claimed, new Set(["b"]))).toEqual([]);
  });

  it("markRestoredEntries claims the ids and drops their still-pending remove overlay", () => {
    const start = { ...twoPage() };
    const trashed = { ...start, restorableTrash: buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [{ entry: entry("a"), snapshotIndex: 0 }]) };
    const withRemove = markRestoredEntries(
      { ...trashed, pendingOverlay: [{ id: "op-a", kind: "remove", entry: entry("a"), collection: { parentId: null, facet: null }, index: 0 }] as unknown as FilesState["pendingOverlay"] },
      ["a"],
    );
    expect(withRemove.pendingOverlay).toEqual([]);
    expect(withRemove.restorableTrash?.restoredIds).toEqual(["a"]);
  });

  it("mergeRestoreRecord keeps earlier rows and claims when a retry merges into the same scope", () => {
    const existing = {
      scope: { sessionId: "s", parentId: null, facet: null },
      entries: [{ entry: entry("a"), snapshotIndex: 0 }],
      restoredIds: ["a"],
    };
    const merged = mergeRestoreRecord(existing, { sessionId: "s", parentId: null, facet: null }, [
      { entry: entry("b"), snapshotIndex: 1 },
    ])!;
    expect(merged.entries.map((item) => item.entry.id)).toEqual(["a", "b"]);
    expect(merged.restoredIds).toEqual(["a"]);
  });

  it("mergeRestoreRecord starts a fresh record when the scope differs", () => {
    const existing = buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [{ entry: entry("a"), snapshotIndex: 0 }])!;
    const merged = mergeRestoreRecord(existing, { sessionId: "s", parentId: "other", facet: null }, [
      { entry: entry("b"), snapshotIndex: 0 },
    ])!;
    expect(merged.scope.parentId).toBe("other");
    expect(merged.entries.map((item) => item.entry.id)).toEqual(["b"]);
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
