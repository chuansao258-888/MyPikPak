// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  folderDisplayKey,
  resolveDisplayMode,
  SEARCH_DISPLAY_KEY,
  type DrivePort,
  type FolderDisplayMode,
} from "../../src/features/files";
import { useDriveDisplayModes } from "../../src/app/hooks/useDriveDisplayModes";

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

  it("DSP-B05: search uses the 'search' row and saving search view never mutates any folder row", async () => {
    vi.useFakeTimers();
    const map = new Map<string, FolderDisplayMode>([
      [
        "folder:a",
        {
          folderKey: "folder:a",
          sortField: "name",
          sortDirection: "asc",
          pinFoldersTop: false,
          viewType: "grid",
          orderSettingGlobal: false,
          viewSettingGlobal: false,
          updatedAtMs: 100,
        },
      ],
      [
        SEARCH_DISPLAY_KEY,
        {
          folderKey: SEARCH_DISPLAY_KEY,
          sortField: "modifiedAt",
          sortDirection: "desc",
          pinFoldersTop: true,
          viewType: "list",
          orderSettingGlobal: false,
          viewSettingGlobal: false,
          updatedAtMs: 200,
        },
      ],
    ]);
    expect(resolveDisplayMode(map, SEARCH_DISPLAY_KEY).viewMode).toBe("list");
    expect(resolveDisplayMode(map, "folder:a").viewMode).toBe("grid");

    const displayList = vi.fn().mockResolvedValue({
      entries: Array.from(map.values()),
    });
    const displaySet = vi.fn().mockImplementation(async (input) => ({
      folderKey: input.folderKey,
      sortField: input.sortField ?? null,
      sortDirection: input.sortDirection ?? null,
      pinFoldersTop: input.pinFoldersTop ?? null,
      viewType: input.viewType ?? null,
      orderSettingGlobal: Boolean(input.orderSettingGlobal),
      viewSettingGlobal: Boolean(input.viewSettingGlobal),
      updatedAtMs: 300,
    }));
    const drivePort = { listDirectory: vi.fn(), displayList, displaySet } as unknown as DrivePort;

    const { result } = renderHook(() =>
      useDriveDisplayModes({ sessionId: "s-search", drivePort }),
    );
    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.resolve(SEARCH_DISPLAY_KEY).viewMode).toBe("list");
    expect(result.current.resolve("folder:a").viewMode).toBe("grid");

    act(() => {
      result.current.saveView(SEARCH_DISPLAY_KEY, "grid");
    });
    expect(result.current.resolve(SEARCH_DISPLAY_KEY).viewMode).toBe("grid");
    expect(result.current.resolve("folder:a").viewMode).toBe("grid");
    expect(result.current.resolve("folder:a").sortField).toBe("name");

    await act(async () => {
      vi.advanceTimersByTime(300);
    });
    expect(displaySet).toHaveBeenCalledTimes(1);
    expect(displaySet).toHaveBeenCalledWith({
      expectedSessionId: "s-search",
      folderKey: SEARCH_DISPLAY_KEY,
      viewType: "grid",
    });
  });

  it("DSP-B02: saveView per folder, global-flag write routing to 'global', and toggling order/view global flags", async () => {
    vi.useFakeTimers();
    const displayList = vi.fn().mockResolvedValue({
      entries: [
        {
          folderKey: "folder:a",
          sortField: "name",
          sortDirection: "asc",
          pinFoldersTop: false,
          viewType: "grid",
          orderSettingGlobal: false,
          viewSettingGlobal: false,
          updatedAtMs: 10,
        },
        {
          folderKey: "folder:b",
          sortField: "sizeBytes",
          sortDirection: "desc",
          pinFoldersTop: true,
          viewType: "list",
          orderSettingGlobal: false,
          viewSettingGlobal: false,
          updatedAtMs: 20,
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
      updatedAtMs: 30,
    }));
    const drivePort = { listDirectory: vi.fn(), displayList, displaySet } as unknown as DrivePort;

    const { result } = renderHook(() =>
      useDriveDisplayModes({ sessionId: "s-global", drivePort }),
    );
    await act(async () => {
      await Promise.resolve();
    });

    // 1. Per-folder saveView writes folder:a only (folder:b unaffected).
    act(() => {
      result.current.saveView("folder:a", "list");
    });
    await act(async () => {
      vi.advanceTimersByTime(300);
    });
    expect(displaySet).toHaveBeenLastCalledWith({
      expectedSessionId: "s-global",
      folderKey: "folder:a",
      viewType: "list",
    });
    expect(result.current.resolve("folder:a").viewMode).toBe("list");
    expect(result.current.resolve("folder:b").viewMode).toBe("list");

    // 2. Toggle orderSettingGlobal & viewSettingGlobal ON -> writes global row immediately.
    act(() => {
      result.current.toggleOrderGlobal({
        sortField: "name",
        sortDirection: "asc",
        foldersFirst: false,
      });
    });
    expect(displaySet).toHaveBeenLastCalledWith({
      expectedSessionId: "s-global",
      folderKey: "global",
      orderSettingGlobal: true,
      sortField: "name",
      sortDirection: "asc",
      pinFoldersTop: false,
    });
    expect(result.current.resolve("folder:b")).toMatchObject({
      sortField: "name",
      sortDirection: "asc",
      foldersFirst: false,
      orderSettingGlobal: true,
    });

    act(() => {
      result.current.toggleViewGlobal("grid");
    });
    expect(displaySet).toHaveBeenLastCalledWith({
      expectedSessionId: "s-global",
      folderKey: "global",
      viewSettingGlobal: true,
      viewType: "grid",
    });
    expect(result.current.resolve("folder:b")).toMatchObject({
      viewMode: "grid",
      viewSettingGlobal: true,
    });

    // 3. With global flags ON, saving sort/view writes the 'global' row, NOT 'folder:a'.
    displaySet.mockClear();
    act(() => {
      result.current.saveSort("folder:a", {
        sortField: "modifiedAt",
        sortDirection: "desc",
        foldersFirst: true,
      });
      result.current.saveView("folder:a", "list");
    });
    await act(async () => {
      vi.advanceTimersByTime(300);
    });
    expect(displaySet).toHaveBeenCalledTimes(1);
    expect(displaySet).toHaveBeenCalledWith({
      expectedSessionId: "s-global",
      folderKey: "global",
      sortField: "modifiedAt",
      sortDirection: "desc",
      pinFoldersTop: true,
      viewType: "list",
    });

    // 4. Toggling flags back OFF restores per-folder resolution.
    act(() => {
      result.current.toggleOrderGlobal({
        sortField: "modifiedAt",
        sortDirection: "desc",
        foldersFirst: true,
      });
      result.current.toggleViewGlobal("list");
    });
    expect(result.current.resolve("folder:b")).toMatchObject({
      sortField: "sizeBytes",
      sortDirection: "desc",
      foldersFirst: true,
      viewMode: "list",
      orderSettingGlobal: false,
      viewSettingGlobal: false,
    });
  });
});
