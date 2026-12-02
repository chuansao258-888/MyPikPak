import { act, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useThumbnails } from "../../src/features/files/hooks/useThumbnails";
import type { CollectionEntry } from "../../src/components";
import type { DrivePort } from "../../src/features/files";

afterEach(() => vi.useRealTimers());
const image = (id: string): CollectionEntry => ({ id, name: id, kind: "file", category: "image", sizeLabel: "", modifiedLabel: "" });

it("PERF-L07 cancels immediately and coalesces scrolling after immediate first paint", async () => {
  vi.useFakeTimers();
  const requestThumbnailHandles = vi.fn((_input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[] }) => new Promise<{ entryId: string; url: string }[]>(() => {}));
  const cancelThumbnails = vi.fn(async () => {});
  const port = { listDirectory: vi.fn(), requestThumbnailHandles, cancelThumbnails } as unknown as DrivePort;
  const { result } = renderHook(() => useThumbnails({ sessionId: "s", drivePort: port }));
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(1);
  act(() => result.current.onVisibleEntriesChange([image("b")]));
  expect(cancelThumbnails).toHaveBeenCalledWith({ expectedSessionId: "s", entryIds: ["a"] });
  act(() => result.current.onVisibleEntriesChange([image("c")]));
  act(() => vi.advanceTimersByTime(79));
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(1);
  act(() => vi.advanceTimersByTime(1));
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(2);
  expect(requestThumbnailHandles.mock.calls[1]?.[0]).toEqual({ expectedSessionId: "s", entries: [{ entryId: "c", modifiedAt: null }] });
});

it("PERF-L07 discards responses for entries that left the viewport", async () => {
  let resolve!: (value: { entryId: string; url: string }[]) => void;
  const requestThumbnailHandles = vi.fn(() => new Promise<{ entryId: string; url: string }[]>(done => { resolve = done; }));
  const port = { listDirectory: vi.fn(), requestThumbnailHandles, cancelThumbnails: vi.fn(async () => {}) } as unknown as DrivePort;
  const { result } = renderHook(() => useThumbnails({ sessionId: "s", drivePort: port }));
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  act(() => result.current.onVisibleEntriesChange([]));
  await act(async () => { resolve([{ entryId: "a", url: "stale" }]); await Promise.resolve(); });
  expect(result.current.thumbnailUrls.has("a")).toBe(false);
});
