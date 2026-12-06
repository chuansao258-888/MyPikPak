import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useFilesNavigationRequest } from "../../src/app/hooks/useFilesNavigationRequest";
import type { DriveEntryDetail, DriveGetInput, DrivePort } from "../../src/features/files";

const notFound = { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };

type Detail = DriveEntryDetail;

function harness(
  getEntry: (input: DriveGetInput) => Promise<Detail>,
  options: { activePage?: "files" | "search" | "transfers"; hasSearchOrigin?: boolean } = {},
) {
  const drivePort = {
    listDirectory: vi.fn(),
    getEntry,
    displayList: vi.fn(async () => ({ entries: [] })),
    displaySet: vi.fn(async () => ({})),
  } as unknown as DrivePort;
  const activeSessionIdRef = { current: "s1" };
  const setActivePage = vi.fn();
  const { result } = renderHook(() => useFilesNavigationRequest({
    sessionId: "s1",
    activeSessionIdRef,
    activePage: options.activePage ?? "search",
    hasSearchOrigin: options.hasSearchOrigin ?? false,
    drivePort,
    setActivePage,
    handleSessionChanged: vi.fn(),
  }));
  return { drivePort, result, setActivePage };
}

describe("useFilesNavigationRequest BRW-B18", () => {
  it("re-requests root when 全部文件 is selected from a search-origin folder", () => {
    const { result, setActivePage } = harness(() => Promise.reject(notFound), { hasSearchOrigin: true });

    act(() => result.current.handleFilesNav());

    expect(result.current.rootResetSignal).toBe(1);
    expect(setActivePage).toHaveBeenCalledWith("files");
  });

  it("keeps a Files browsing folder when returning from Transfers", () => {
    const { result, setActivePage } = harness(() => Promise.reject(notFound), { activePage: "transfers" });

    act(() => result.current.handleFilesNav());

    expect(result.current.rootResetSignal).toBe(0);
    expect(setActivePage).toHaveBeenCalledWith("files");
  });
});

describe("useFilesNavigationRequest open-folder (R59-E N1, SRC-B04)", () => {
  it("navigates from the local mirror without bumping any revision and without a remote detail call", async () => {
    const getEntry = vi.fn(async (input: DriveGetInput): Promise<Detail> => {
      if (!input.localOnly) return new Promise(() => undefined); // never settles
      return {
        id: input.entryId, name: "海岸与灯塔", kind: "folder" as const, category: "folder" as const,
        sizeBytes: null, modifiedAt: null, starred: false, createdAt: null,
        locationPath: [{ id: null, name: "全部文件" }, { id: "folder-travel", name: "旅行照片" }],
        folderStats: null,
      };
    });
    const { drivePort, result, setActivePage } = harness(getEntry);

    act(() => result.current.handleOpenExtractFolder("folder-sub", "海岸与灯塔"));

    await waitFor(() => expect(result.current.filesNavigate).not.toBeNull());
    expect(result.current.filesNavigate!.path).toEqual([
      { id: null, name: "全部文件" },
      { id: "folder-travel", name: "旅行照片" },
      { id: "folder-sub", name: "海岸与灯塔" },
    ]);
    expect(setActivePage).toHaveBeenCalledWith("files");
    // N1: the local read is the only detail call; the remote fill never blocks navigation.
    expect(getEntry).toHaveBeenCalledTimes(1);
    expect(getEntry).toHaveBeenCalledWith({ entryId: "folder-sub", expectedSessionId: "s1", localOnly: true });
    // No revision bump hook exists on this navigation anymore (contentRevision untouched).
    expect(result.current.rootResetSignal).toBe(0);
    expect(drivePort.displaySet).not.toHaveBeenCalled();
    expect(drivePort.displayList).not.toHaveBeenCalled();
  });

  it("on a mirror miss navigates with the hit name at once and fills the path from the network", async () => {
    const remote = {
      resolve: null as null | ((value: Detail) => void),
    };
    const getEntry = vi.fn((input: DriveGetInput): Promise<Detail> => {
      if (input.localOnly) return Promise.reject(notFound);
      return new Promise((resolve) => { remote.resolve = resolve; });
    });
    const { result, setActivePage } = harness(getEntry);

    act(() => result.current.handleOpenExtractFolder("folder-sub", "海岸与灯塔"));

    await waitFor(() => expect(result.current.filesNavigate).not.toBeNull());
    expect(result.current.filesNavigate!.path).toEqual([
      { id: null, name: "全部文件" },
      { id: "folder-sub", name: "海岸与灯塔" },
    ]);
    expect(setActivePage).toHaveBeenCalledWith("files");
    expect(getEntry).toHaveBeenCalledTimes(2); // the fill runs in the background

    remote.resolve!({
      id: "folder-sub", name: "海岸与灯塔", kind: "folder", category: "folder",
      sizeBytes: null, modifiedAt: null, starred: false, createdAt: null,
      locationPath: [{ id: null, name: "全部文件" }, { id: "folder-travel", name: "旅行照片" }],
      folderStats: null,
    });
    await waitFor(() => expect(result.current.filesNavigate!.path).toHaveLength(3));
    expect(result.current.rootResetSignal).toBe(0);
  });
});
