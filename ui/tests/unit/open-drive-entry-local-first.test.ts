import { describe, expect, it, vi } from "vitest";
import { openDriveEntry, type OpenDriveEntryDeps } from "../../src/app/openDriveEntry";
import type { DriveEntryDetail } from "../../src/features/files";

const rootCrumb = { id: null, name: "我的云盘" };
const detail: DriveEntryDetail = {
  id: "work-1", name: "作品", kind: "folder", category: "folder", sizeBytes: null,
  modifiedAt: null, starred: false, locationPath: [rootCrumb], createdAt: null, folderStats: null,
};

function deps(getEntry: NonNullable<OpenDriveEntryDeps["getEntry"]>) {
  return {
    sessionId: "sess", getEntry, activeSessionIdRef: { current: "sess" },
    canPlayMedia: true, openMediaEntry: vi.fn(), setFilesNavigate: vi.fn(),
    clearFilesSearchOrigin: vi.fn(), openFilesPage: vi.fn(), navSeqRef: { current: 0 },
  } satisfies OpenDriveEntryDeps;
}

describe("FB-09a openDriveEntry local first", () => {
  it("open_drive_entry_local_hit_skips_remote_get", async () => {
    const getEntry = vi.fn(async (input: { localOnly?: boolean }) => {
      expect(input.localOnly).toBe(true);
      return detail;
    });
    const d = deps(getEntry);
    openDriveEntry(d, { id: "work-1", kind: "folder", category: "folder" });
    await vi.waitFor(() => expect(d.openFilesPage).toHaveBeenCalledTimes(1));
    expect(getEntry).toHaveBeenCalledTimes(1);
    expect(getEntry).toHaveBeenCalledWith({ entryId: "work-1", expectedSessionId: "sess", localOnly: true });
    expect(d.setFilesNavigate).toHaveBeenCalledWith(expect.objectContaining({
      path: [rootCrumb, { id: "work-1", name: "作品" }],
    }));
  });

  it("open_drive_entry_local_miss_falls_back_to_remote", async () => {
    const getEntry = vi.fn(async (input: { localOnly?: boolean }) => {
      if (input.localOnly) throw { code: "drive_not_found" };
      return detail;
    });
    const d = deps(getEntry);
    openDriveEntry(d, { id: "work-1", kind: "folder", category: "folder" });
    await vi.waitFor(() => expect(d.openFilesPage).toHaveBeenCalledTimes(1));
    expect(getEntry).toHaveBeenCalledTimes(2);
    expect(getEntry.mock.calls[1]![0]).toEqual({ entryId: "work-1", expectedSessionId: "sess" });
  });

  it("open_drive_entry_other_error_does_not_call_remote", async () => {
    const getEntry = vi.fn(async () => { throw { code: "network_failed" }; });
    const d = deps(getEntry);
    const onFailed = vi.fn();
    openDriveEntry(d, { id: "work-1", kind: "folder", category: "folder" }, onFailed);
    await vi.waitFor(() => expect(onFailed).toHaveBeenCalledWith("network_failed"));
    expect(getEntry).toHaveBeenCalledTimes(1);
    expect(d.openFilesPage).not.toHaveBeenCalled();
  });

  it("open_drive_entry_latest_open_wins_over_stale_local_answer", async () => {
    let resolveLocal: ((value: DriveEntryDetail) => void) | undefined;
    const getEntry = vi.fn((input: { entryId: string; localOnly?: boolean }) => {
      if (input.entryId === "first") return new Promise<DriveEntryDetail>((resolve) => { resolveLocal = resolve; });
      return Promise.resolve({ ...detail, id: "second", name: "第二个" });
    });
    const d = deps(getEntry);
    openDriveEntry(d, { id: "first", kind: "folder", category: "folder" });
    openDriveEntry(d, { id: "second", kind: "folder", category: "folder" });
    await vi.waitFor(() => expect(d.openFilesPage).toHaveBeenCalledTimes(1));
    resolveLocal?.(detail);
    await Promise.resolve();
    expect(d.setFilesNavigate).toHaveBeenCalledTimes(1);
    expect(d.setFilesNavigate.mock.calls[0]![0].path.at(-1)).toEqual({ id: "second", name: "第二个" });
  });
});
