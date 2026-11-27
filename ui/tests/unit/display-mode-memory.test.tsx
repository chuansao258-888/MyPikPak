// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  folderDisplayKey,
  resolveDisplayMode,
  type DrivePort,
  type FolderDisplayMode,
} from "../../src/features/files";
import { useDriveDisplayModes } from "../../src/features/files/hooks/useDriveDisplayModes";

describe("displayModeMemory", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("resolves defaults for unsaved folders, per-folder overrides, and global flags", () => {
    const map = new Map<string, FolderDisplayMode>([
      [
        "folder:a",
        {
          folderKey: "folder:a",
          sortField: "name",
          sortDirection: "asc",
          pinFoldersTop: false,
          viewType: "list",
          orderSettingGlobal: false,
          viewSettingGlobal: false,
          updatedAtMs: 100,
        },
      ],
    ]);

    expect(resolveDisplayMode(map, "folder:a")).toEqual({
      sortField: "name",
      sortDirection: "asc",
      foldersFirst: false,
      viewMode: "list",
      orderSettingGlobal: false,
      viewSettingGlobal: false,
    });
    expect(resolveDisplayMode(map, "folder:b")).toEqual({
      sortField: "modifiedAt",
      sortDirection: "desc",
      foldersFirst: true,
      viewMode: "grid",
      orderSettingGlobal: false,
      viewSettingGlobal: false,
    });

    map.set("global", {
      folderKey: "global",
      sortField: "sizeBytes",
      sortDirection: "desc",
      pinFoldersTop: true,
      viewType: "list",
      orderSettingGlobal: true,
      viewSettingGlobal: false,
      updatedAtMs: 200,
    });

    expect(resolveDisplayMode(map, "folder:a")).toEqual({
      sortField: "sizeBytes",
      sortDirection: "desc",
      foldersFirst: true,
      viewMode: "list",
      orderSettingGlobal: true,
      viewSettingGlobal: false,
    });
    expect(folderDisplayKey(null, null)).toBe("folder:root");
    expect(folderDisplayKey(null, "recent")).toBe("facet:recent");
    expect(folderDisplayKey(null, "starred")).toBe("facet:starred");
    expect(folderDisplayKey("abc", null)).toBe("folder:abc");
  });

  it("loads saved map once after sign-in and debounces folder saves by 300ms", async () => {
    vi.useFakeTimers();
    const displayList = vi.fn().mockResolvedValue({
      entries: [
        {
          folderKey: "folder:a",
          sortField: "name",
          sortDirection: "asc",
          pinFoldersTop: true,
          viewType: "grid",
          orderSettingGlobal: false,
          viewSettingGlobal: false,
          updatedAtMs: 1,
        },
      ],
    });
    const displaySet = vi.fn().mockImplementation(async (input) => ({
      folderKey: input.folderKey,
      sortField: input.sortField ?? null,
      sortDirection: input.sortDirection ?? null,
      pinFoldersTop: input.pinFoldersTop ?? null,
      viewType: input.viewType ?? null,
      orderSettingGlobal: Boolean(input.orderSettingGlobal),
      viewSettingGlobal: Boolean(input.viewSettingGlobal),
      updatedAtMs: 2,
    }));
    const drivePort = {
      listDirectory: vi.fn(),
      displayList,
      displaySet,
    } as unknown as DrivePort;

    const { result } = renderHook(() =>
      useDriveDisplayModes({ sessionId: "s-1", drivePort }),
    );
    await act(async () => {
      await Promise.resolve();
    });
    expect(displayList).toHaveBeenCalledTimes(1);
    expect(result.current.resolve("folder:a").sortField).toBe("name");
    expect(result.current.resolve("folder:b").sortField).toBe("modifiedAt");

    act(() => {
      result.current.saveSort("folder:a", {
        sortField: "sizeBytes",
        sortDirection: "desc",
        foldersFirst: false,
      });
    });
    expect(result.current.resolve("folder:a").sortField).toBe("sizeBytes");
    expect(result.current.resolve("folder:b").sortField).toBe("modifiedAt");
    expect(displaySet).not.toHaveBeenCalled();

    await act(async () => {
      vi.advanceTimersByTime(300);
    });
    expect(displaySet).toHaveBeenCalledWith({
      expectedSessionId: "s-1",
      folderKey: "folder:a",
      sortField: "sizeBytes",
      sortDirection: "desc",
      pinFoldersTop: false,
    });
  });
});
