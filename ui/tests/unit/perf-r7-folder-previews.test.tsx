import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useThumbnails } from "../../src/features/files/hooks/useThumbnails";
import type { CollectionEntry } from "../../src/components";
import type { DrivePort } from "../../src/features/files";

it("PERF-L04 lazily fetches visible folder previews once including empty folders", async () => {
  const folderPreviews = vi.fn(async () => ({ a: [{ id: "child", category: "image" as const, modifiedAt: null }] }));
  const requestThumbnailHandles = vi.fn(async () => []);
  const port = { listDirectory: vi.fn(), folderPreviews, requestThumbnailHandles } as unknown as DrivePort;
  const folders: CollectionEntry[] = ["a", "empty"].map(id => ({ id, name: id, kind: "folder", category: "folder", sizeLabel: "", modifiedLabel: "" }));
  const { result } = renderHook(() => useThumbnails({ sessionId: "s", drivePort: port }));
  await act(async () => { result.current.onVisibleEntriesChange(folders); await Promise.resolve(); await Promise.resolve(); });
  expect(folderPreviews).toHaveBeenCalledTimes(1);
  expect(requestThumbnailHandles).toHaveBeenCalledWith({ expectedSessionId: "s", entries: [{ entryId: "child", modifiedAt: null }] });
  expect(result.current.folderPreviews.get("empty")).toEqual([]);
  act(() => result.current.onVisibleEntriesChange(folders));
  expect(folderPreviews).toHaveBeenCalledTimes(1);
});

it("PERF-L04 does not expose a prior session's folder previews", async () => {
  const folderPreviews = vi.fn(async () => ({ a: [{ id: "private-child", category: "image" as const, modifiedAt: null }] }));
  const port = { listDirectory: vi.fn(), folderPreviews } as unknown as DrivePort;
  const folder: CollectionEntry = { id: "a", name: "a", kind: "folder", category: "folder", sizeLabel: "", modifiedLabel: "" };
  const { result, rerender } = renderHook(({ sessionId }) => useThumbnails({ sessionId, drivePort: port }), { initialProps: { sessionId: "one" } });
  await act(async () => { result.current.onVisibleEntriesChange([folder]); await Promise.resolve(); });
  expect(result.current.folderPreviews.has("a")).toBe(true);
  rerender({ sessionId: "two" });
  expect(result.current.folderPreviews.has("a")).toBe(false);
});
