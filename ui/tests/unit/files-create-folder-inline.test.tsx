import { describe, expect, it } from "vitest";
import {
  beginOptimisticFilesOperation,
  createInitialFilesState,
  rollbackOptimisticFilesOperation,
  settleCreatedFilesEntry,
  settleFilesRequest,
} from "../../src/features/files/state/reducer";
import type { DriveEntry } from "../../src/features/files/state/types";

const entry = (id: string, name: string, kind: "folder" | "file" = "folder"): DriveEntry => ({
  id, name, kind, category: kind === "folder" ? "folder" : "other",
  sizeBytes: kind === "folder" ? null : 1, modifiedAt: null, starred: false,
});

const ready = (items: DriveEntry[]) => ({
  ...createInitialFilesState("s"),
  query: { ...createInitialFilesState("s").query, sortField: "name" as const, sortDirection: "asc" as const },
  items,
  inFlight: null,
  loadStatus: "ready" as const,
});

describe("FB-03 new folder appears in place", () => {
  it("inserts the optimistic and settled folder at its sorted index", () => {
    const initial = ready([entry("alpha", "Alpha"), entry("gamma", "Gamma"), entry("file-a", "a.mp4", "file")]);
    const pendingEntry = entry("pending:req-1", "Beta");
    const pending = beginOptimisticFilesOperation(initial, "req-1:new", {
      id: "req-1:new", kind: "add", entry: pendingEntry,
    });
    expect(pending.items.map((item) => item.id)).toEqual(["alpha", "pending:req-1", "gamma", "file-a"]);

    const created = entry("created-beta", "Beta");
    const settled = settleCreatedFilesEntry(pending, "pending:req-1", "req-1:new", created);
    expect(settled.pendingOverlay).toEqual([]);
    expect(settled.items.map((item) => item.id)).toEqual(["alpha", "created-beta", "gamma", "file-a"]);
  });

  it("keeps the created folder through a stale in-flight localOnly response", () => {
    const initial = ready([entry("alpha", "Alpha")]);
    const scope = {
      sessionId: "s", parentId: null, facet: null, epoch: initial.requestEpoch,
      cursor: undefined, kind: "initial" as const, query: initial.query, localOnly: true,
    };
    const pending = beginOptimisticFilesOperation(
      { ...initial, inFlight: scope },
      "req-1:new",
      { id: "req-1:new", kind: "add", entry: entry("pending:req-1", "Beta") },
    );
    const settled = settleCreatedFilesEntry(pending, "pending:req-1", "req-1:new", entry("created-beta", "Beta"));
    // A response that started BEFORE the create settled still carries only the old list.
    const stale = settleFilesRequest(settled, scope, {
      ok: true,
      data: { items: [entry("alpha", "Alpha")], nextCursor: null },
    });
    expect(stale.state.items.map((item) => item.id)).toEqual(["alpha", "created-beta"]);
  });

  it("rolls back the optimistic folder when create fails", () => {
    const initial = ready([entry("alpha", "Alpha")]);
    const pending = beginOptimisticFilesOperation(initial, "req-1:new", {
      id: "req-1:new", kind: "add", entry: entry("pending:req-1", "Beta"),
    });
    const failed = rollbackOptimisticFilesOperation(pending, ["req-1:new"]);
    expect(failed.items.map((item) => item.id)).toEqual(["alpha"]);
    expect(failed.pendingOverlay).toEqual([]);
  });
});
