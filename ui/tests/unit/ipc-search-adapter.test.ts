import { describe, expect, it, vi } from "vitest";
import { createSearchAdapter } from "../../src/ipc/searchAdapter";
import { createDriveAdapter } from "../../src/ipc/driveAdapter";
import type { CapabilitySnapshotDto } from "../../src/ipc/generated/bindings";

const commands = vi.hoisted(() => ({
  searchQuery: vi.fn(),
  searchHistoryList: vi.fn(),
  searchHistoryRemove: vi.fn(),
  searchHistoryClear: vi.fn(),
  searchIndexStatus: vi.fn(),
  searchRebuild: vi.fn(),
  searchCancelRebuild: vi.fn(),
  searchNamesTaken: vi.fn(),
  driveList: vi.fn(),
  driveListFacet: vi.fn(),
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({ getCurrentWebviewWindow: () => ({ label: "workspace" }) }));

const capability = (ids: string[]): CapabilitySnapshotDto => ({
  operations: ids.map((operationId) => ({
    operationId, enabled: true, capabilityFamily: "PK-SEARCH", surface: "UNDECIDED",
    evidenceLevel: "SOURCE_CANDIDATE", status: "NOT_RUN", implementedInModule: "M7",
  })),
});

describe("search IPC adapter", () => {
  it("maps every command through the generated bindings with expectedSessionId fences", async () => {
    const { searchPort } = createSearchAdapter(capability(["drive.list.children"]));
    commands.searchQuery.mockResolvedValueOnce({ items: [], nextCursor: null, coverage: { source: "none", completeness: "none", reason: null } });
    await searchPort.query({ keyword: "海边", filter: "image", cursor: null, expectedSessionId: "S" });
    expect(commands.searchQuery).toHaveBeenCalledWith({ keyword: "海边", filter: "image", cursor: null, expectedSessionId: "S" });
    commands.searchHistoryList.mockResolvedValueOnce({ keywords: ["海边", "夜空"] });
    await expect(searchPort.historyList({ expectedSessionId: "S" })).resolves.toEqual(["海边", "夜空"]);
    commands.searchHistoryRemove.mockResolvedValueOnce({ keywords: ["海边"] });
    await expect(searchPort.historyRemove({ keyword: "夜空", expectedSessionId: "S" })).resolves.toEqual(["海边"]);
    commands.searchHistoryClear.mockResolvedValueOnce({ keywords: [] });
    await expect(searchPort.historyClear({ expectedSessionId: "S" })).resolves.toEqual([]);
    commands.searchIndexStatus.mockResolvedValueOnce({
      phase: "active", generation: 2, coverage: { source: "local", completeness: "partial", reason: "limit" },
      scannedDirectories: 6, indexedEntries: 20, supportedFilters: ["starred"], lastError: null,
    });
    await expect(searchPort.indexStatus({ expectedSessionId: "S" })).resolves.toMatchObject({ phase: "active", generation: 2 });
    commands.searchRebuild.mockResolvedValueOnce({ phase: "building" });
    await expect(searchPort.rebuild!({ expectedSessionId: "S" })).resolves.toMatchObject({ phase: "building" });
    commands.searchCancelRebuild.mockResolvedValueOnce({ phase: "failed" });
    await expect(searchPort.cancelRebuild({ expectedSessionId: "S" })).resolves.toMatchObject({ phase: "failed" });
    commands.searchNamesTaken.mockResolvedValueOnce({
      parentId: "p1", items: [{ taken: true, takenBy: "e1", suggestedName: "旅行(1)" }],
    });
    const namesInput = {
      expectedSessionId: "S", parentId: "p1", renameEntryId: null,
      items: [{ name: "旅行", kind: "folder" as const }],
    };
    await expect(searchPort.namesTaken!(namesInput)).resolves.toEqual({
      parentId: "p1", items: [{ taken: true, takenBy: "e1", suggestedName: "旅行(1)" }],
    });
    expect(commands.searchNamesTaken).toHaveBeenCalledWith(namesInput);
  });

  it("drops rebuild when the index source capability (drive.list.children) is off", () => {
    const { searchPort } = createSearchAdapter(capability([]));
    expect(searchPort.rebuild).toBeUndefined();
  });

  it("normalizes search errors from the wire", async () => {
    const { searchPort } = createSearchAdapter(capability([]));
    commands.searchQuery.mockRejectedValueOnce({
      code: "search_cursor_expired", messageKey: "search.cursor_expired", retry: "none", operationId: "search_query",
    });
    await expect(searchPort.query({ keyword: "k", expectedSessionId: "S" })).rejects.toEqual({
      code: "search_cursor_expired", messageKey: "search.cursor_expired", retry: "none", operationId: "search_query",
    });
    commands.searchIndexStatus.mockRejectedValueOnce("internal detail with a private path");
    await expect(searchPort.indexStatus({ expectedSessionId: "S" })).rejects.toEqual({
      code: "ipc_failed", messageKey: "ipc.failed", retry: "manual",
    });
  });

  it("drive adapter exposes listFacet only with drive.list.facet", async () => {
    const { drivePort } = createDriveAdapter(capability(["drive.list.children", "drive.list.facet"]));
    expect(drivePort.listFacet).toBeDefined();
    commands.driveListFacet.mockResolvedValueOnce({ items: [], nextCursor: null });
    await drivePort.listFacet!({ facet: "recent", expectedSessionId: "S" });
    expect(commands.driveListFacet).toHaveBeenCalledWith({ facet: "recent", expectedSessionId: "S" });
    const off = createDriveAdapter(capability(["drive.list.children"]));
    expect(off.drivePort.listFacet).toBeUndefined();
  });
});
