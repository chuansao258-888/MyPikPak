import { describe, expect, it } from "vitest";
import { beginOptimisticFilesOperation, createInitialFilesState, rollbackOptimisticFilesOperation, settleFilesRequest, settleOptimisticFilesOperation } from "../../src/features/files/state/reducer";
import type { DriveEntry } from "../../src/features/files/state/types";

const entry = (id: string, name = id): DriveEntry => ({ id, name, kind: "file", category: "other", sizeBytes: 1, modifiedAt: null, starred: false });
const ready = (items: DriveEntry[]) => ({ ...createInitialFilesState("s"), query: { ...createInitialFilesState("s").query, sortField: "name" as const, sortDirection: "asc" as const }, items, inFlight: null, loadStatus: "ready" as const });

describe("BRW-B13 pending overlay", () => {
  it("removes trash rows immediately and prevents a local refresh from resurrecting them", () => {
    const initial = ready([entry("a"), entry("b")]);
    const pending = beginOptimisticFilesOperation(initial, "trash:a", { id: "trash:a", kind: "remove", entry: initial.items[0]! });
    expect(pending.items.map((item) => item.id)).toEqual(["b"]);
    const scoped = { ...pending, inFlight: { sessionId: "s", parentId: null, facet: null, epoch: pending.requestEpoch, cursor: undefined, kind: "initial" as const, query: pending.query, localOnly: true, preserveVisible: true } };
    expect(settleFilesRequest(scoped, scoped.inFlight!, { ok: true, data: { items: [entry("a"), entry("b")], nextCursor: null } }).state.items.map((item) => item.id)).toEqual(["b"]);
  });

  it("a rejected batch restores rows at their snapshot indices without re-sorting", () => {
    const initial = ready([entry("a"), entry("b"), entry("c")]);
    const both = beginOptimisticFilesOperation(beginOptimisticFilesOperation(initial, "a", { id: "a", kind: "remove", entry: initial.items[0]!, snapshotIndex: 0 }), "b", { id: "b", kind: "remove", entry: initial.items[1]!, snapshotIndex: 1 });
    const failed = rollbackOptimisticFilesOperation(settleOptimisticFilesOperation(both, ["a"]), ["b"]);
    expect(failed.items.map((item) => item.id)).toEqual(["c", "b"]);
    expect(failed.pendingOverlay.map((item) => item.id)).toEqual([]);
  });

  it("R17-F1 restores one row at the earliest rolled-back snapshot", () => {
    const initial = ready([entry("a"), entry("b"), entry("c")]);
    const starred = beginOptimisticFilesOperation(initial, "star:b", {
      id: "star:b", kind: "patch", entry: initial.items[1]!, patch: { starred: true },
    });
    const trashed = beginOptimisticFilesOperation(starred, "trash:b", {
      id: "trash:b", kind: "remove", entry: starred.items[1]!, snapshotIndex: 2,
    });
    const laterOnly = rollbackOptimisticFilesOperation(trashed, ["trash:b"]);
    expect(laterOnly.items).toEqual([initial.items[0], initial.items[2], starred.items[1]]);
    expect(laterOnly.pendingOverlay).toEqual(starred.pendingOverlay);
    const both = rollbackOptimisticFilesOperation(trashed, ["trash:b", "star:b"]);
    expect(both.items).toEqual(initial.items);
    expect(both.pendingOverlay).toEqual([]);
  });

  it("F8 rolls back an add and a remove of that row to nothing, and the remove alone brings it back", () => {
    const initial = ready([entry("a")]);
    const added = beginOptimisticFilesOperation(initial, "add:new", { id: "add:new", kind: "add", entry: entry("new") });
    expect(added.items.map((item) => item.id)).toEqual(["a", "new"]);
    const removed = beginOptimisticFilesOperation(added, "remove:new", { id: "remove:new", kind: "remove", entry: entry("new") });
    expect(removed.items.map((item) => item.id)).toEqual(["a"]);
    const onlyRemove = rollbackOptimisticFilesOperation(removed, ["remove:new"]);
    expect(onlyRemove.items.map((item) => item.id)).toEqual(["a", "new"]);
    const both = rollbackOptimisticFilesOperation(removed, ["add:new", "remove:new"]);
    expect(both.items.map((item) => item.id)).toEqual(["a"]);
    expect(both.pendingOverlay).toEqual([]);
  });

  it("does not add a patch for an absent row or an add from another parent", () => {
    const initial = ready([entry("a"), entry("b")]);
    const patched = beginOptimisticFilesOperation(initial, "patch:missing", {
      id: "patch:missing", kind: "patch", entry: entry("missing"), patch: { name: "leak" },
    });
    expect(patched.items.map((item) => item.id)).toEqual(["a", "b"]);
    const elsewhere = { ...patched, parentId: "elsewhere" };
    const added = beginOptimisticFilesOperation(elsewhere, "add:elsewhere", { id: "add:elsewhere", kind: "add", entry: entry("new") });
    const here = { ...added, parentId: null };
    expect(settleFilesRequest({ ...here, inFlight: { sessionId: "s", parentId: null, facet: null, epoch: here.requestEpoch, cursor: undefined, kind: "initial", query: here.query } }, { sessionId: "s", parentId: null, facet: null, epoch: here.requestEpoch, cursor: undefined, kind: "initial", query: here.query }, { ok: true, data: { items: [entry("a"), entry("b")], nextCursor: null } }).state.items.map((item) => item.id)).toEqual(["a", "b"]);
  });

  it("drops an unknown remove once an authoritative page no longer has the row", () => {
    const initial = ready([entry("a"), entry("b")]);
    const unknown = beginOptimisticFilesOperation(initial, "unknown", { id: "unknown", kind: "remove", entry: initial.items[0]! });
    const marked = { ...unknown, pendingOverlay: unknown.pendingOverlay.map((item) => ({ ...item, status: "unknown" as const })) };
    const scope = { sessionId: "s", parentId: null, facet: null, epoch: marked.requestEpoch, cursor: undefined, kind: "initial" as const, query: marked.query };
    const settled = settleFilesRequest({ ...marked, inFlight: scope }, scope, { ok: true, data: { items: [entry("b")], nextCursor: null } }).state;
    expect(settled.pendingOverlay).toEqual([]);
  });

  it("patches stars immediately and restores the original star on failure", () => {
    const initial = ready([entry("a")]);
    const pending = beginOptimisticFilesOperation(initial, "star", { id: "star", kind: "patch", entry: initial.items[0]!, patch: { starred: true } });
    expect(pending.items[0]!.starred).toBe(true);
    expect(rollbackOptimisticFilesOperation(pending, ["star"]).items[0]!.starred).toBe(false);
  });
});
