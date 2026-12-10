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
  // THC-B18: trailing send fires at the 250ms throttle deadline (one timer, never reset by later changes).
  act(() => vi.advanceTimersByTime(249));
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(1);
  act(() => vi.advanceTimersByTime(1));
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(2);
  expect(requestThumbnailHandles.mock.calls[1]?.[0]).toEqual({ expectedSessionId: "s", entries: [{ entryId: "c", modifiedAt: null }] });
});

it("thc_b18_continuous_scroll_issues_requests_mid_gesture", () => {
  vi.useFakeTimers();
  const requestThumbnailHandles = vi.fn((_input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[] }) => new Promise<{ entryId: string; url: string }[]>(() => {}));
  const port = { listDirectory: vi.fn(), requestThumbnailHandles, cancelThumbnails: vi.fn(async () => {}) } as unknown as DrivePort;
  const { result } = renderHook(() => useThumbnails({ sessionId: "s-b18a", drivePort: port }));
  // ~1s continuous drag: a visible-set change every 16ms without any pause.
  const visible: CollectionEntry[] = [];
  for (let i = 0; i < 63; i++) {
    visible.push(image(`t${i}`));
    act(() => result.current.onVisibleEntriesChange([...visible]));
    act(() => vi.advanceTimersByTime(16));
  }
  // A trailing-only 80ms debounce would have issued exactly 1 request for the whole gesture.
  expect(requestThumbnailHandles.mock.calls.length).toBeGreaterThanOrEqual(3);
});

it("thc_b18_slow_scroll_sends_immediately_on_each_change", () => {
  vi.useFakeTimers();
  const requestThumbnailHandles = vi.fn((_input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[] }) => new Promise<{ entryId: string; url: string }[]>(() => {}));
  const port = { listDirectory: vi.fn(), requestThumbnailHandles, cancelThumbnails: vi.fn(async () => {}) } as unknown as DrivePort;
  const { result } = renderHook(() => useThumbnails({ sessionId: "s-b18b", drivePort: port }));
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(1);
  act(() => vi.advanceTimersByTime(250));
  act(() => result.current.onVisibleEntriesChange([image("b")]));
  // ≥250ms since the last send: leading edge fires now, no timer advance needed.
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(2);
  expect(requestThumbnailHandles.mock.calls[1]?.[0]).toEqual({ expectedSessionId: "s-b18b", entries: [{ entryId: "b", modifiedAt: null }] });
  act(() => vi.advanceTimersByTime(260));
  act(() => result.current.onVisibleEntriesChange([image("c")]));
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(3);
  expect(requestThumbnailHandles.mock.calls[2]?.[0]).toEqual({ expectedSessionId: "s-b18b", entries: [{ entryId: "c", modifiedAt: null }] });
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
