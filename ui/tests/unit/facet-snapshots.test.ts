import { describe, expect, it } from "vitest";
import { beginLocalRefresh, beginOptimisticFilesOperation, rollbackOptimisticFilesOperation, restoreFacetList, createInitialFilesState, settleFilesRequest } from "../../src/features/files/state/reducer";
import { clearFacetSnapshots, peekFacetSnapshot, readFacetSnapshot, saveFacetSnapshot, updateFacetSnapshot } from "../../src/features/files/state/facetSnapshots";

function ready(sessionId: string, facet: "recent" | "starred", id: string) {
  let state = createInitialFilesState(sessionId, facet);
  state = settleFilesRequest(state, state.inFlight!, { ok: true, data: {
    items: [{ id, name: id, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: facet === "starred" }], nextCursor: null,
  } }).state;
  return state;
}

describe("BRW-B15 facet snapshots", () => {
  it("keeps an LRU per session and clears only the requested session", () => {
    clearFacetSnapshots();
    saveFacetSnapshot(ready("one", "recent", "one-recent"), 120);
    saveFacetSnapshot(ready("two", "starred", "two-starred"), 240);
    clearFacetSnapshots("one");
    expect(readFacetSnapshot("one", "recent")).toBeNull();
    expect(readFacetSnapshot("two", "starred")?.scrollTop).toBe(240);
  });

  it("copies snapshots so a silent refresh can preserve visible rows", () => {
    clearFacetSnapshots();
    const state = ready("one", "recent", "cached");
    saveFacetSnapshot(state, 600);
    const snapshot = readFacetSnapshot("one", "recent");
    expect(snapshot?.state.items.map((item) => item.id)).toEqual(["cached"]);
    expect(snapshot?.state.loadStatus).toBe("ready");
    expect(snapshot?.scrollTop).toBe(600);
  });

  it("A3 snapshots keep original rows and restore only live optimistic operations", () => {
    const original = ready("overlay", "recent", "archive");
    const entry = original.items[0]!;
    const pending = beginOptimisticFilesOperation(original, "op", {
      id: "op", kind: "patch", entry, patch: { name: "unpacked" }, action: "unpack",
    });
    saveFacetSnapshot(pending);
    const cached = readFacetSnapshot("overlay", "recent")!.state;
    expect(cached).not.toHaveProperty("pendingOverlay");
    expect(cached.items).toEqual([entry]);

    const nested = { ...pending, parentId: "other", items: [] };
    expect(restoreFacetList(nested, cached).items[0]?.name).toBe("unpacked");
    expect(restoreFacetList(nested, cached).pendingOverlay).toBe(pending.pendingOverlay);
    const rolledBack = rollbackOptimisticFilesOperation(nested, ["op"]);
    expect(rolledBack.items).toEqual([]);
    expect(restoreFacetList(rolledBack, cached).items).toEqual([entry]);
  });

  it("evicts least-recently-used entries beyond 4 per session and updates snapshots in place", () => {
    clearFacetSnapshots();
    for (const key of ["f1", "f2", "f3", "f4", "f5"] as const) {
      saveFacetSnapshot(ready("lru", key as unknown as "recent", key), 100);
    }
    expect(peekFacetSnapshot("lru", "f1" as unknown as "recent")).toBeNull();
    expect(peekFacetSnapshot("lru", "f5" as unknown as "recent")).not.toBeNull();
    updateFacetSnapshot("lru", "f2" as unknown as "recent", (current) => {
      const refreshed = beginLocalRefresh({ ...current.state, inFlight: null, pendingOverlay: [] }, { localOnly: true, silent: true });
      return settleFilesRequest(refreshed, refreshed.inFlight!, {
        ok: true,
        data: { items: [{ id: "f2-updated", name: "f2-updated", kind: "file", category: "doc", sizeBytes: 2, modifiedAt: null, starred: false }], nextCursor: null },
      }).state;
    });
    expect(peekFacetSnapshot("lru", "f2" as unknown as "recent")?.state.items.map((i) => i.id)).toEqual(["f2-updated"]);
    expect(peekFacetSnapshot("lru", "f2" as unknown as "recent")?.scrollTop).toBe(100);
  });
});
