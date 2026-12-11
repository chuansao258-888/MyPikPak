import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useThumbnails } from "../../src/components/useThumbnails";
import type { ThumbnailPort } from "../../src/components/useThumbnails";
import { thumbnailUrlCache } from "../../src/components/thumbnailUrlCache";
import type { CollectionEntry } from "../../src/components";

beforeEach(() => {
  thumbnailUrlCache.reset();
  vi.useFakeTimers();
});
afterEach(() => vi.useRealTimers());

const image = (id: string): CollectionEntry => ({
  id,
  name: id,
  kind: "file",
  category: "image",
  sizeLabel: "",
  modifiedLabel: "",
});

type HandlesInput = { expectedSessionId: string; entries: { entryId: string; modifiedAt: string | null; retry?: boolean }[] };

function harness() {
  const calls: HandlesInput[] = [];
  let resolveNext: ((value: { entryId: string; url: string }[]) => void) | null = null;
  const requestThumbnailHandles = vi.fn((input: HandlesInput) => {
    calls.push(input);
    return new Promise<{ entryId: string; url: string }[]>((resolve) => {
      resolveNext = resolve;
    });
  });
  const cancelThumbnails = vi.fn(async () => {});
  const port = { requestThumbnailHandles, cancelThumbnails } as unknown as ThumbnailPort;
  const settleLast = (handles: { entryId: string; url: string }[]) => {
    act(() => {
      resolveNext?.(handles);
      resolveNext = null;
    });
  };
  return { calls, port, cancelThumbnails, settleLast };
}

/**
 * THC-S14 (PR-3a): a failed tile does NOT issue its own request — its id
 * joins the next THC-B18 throttled send carrying `retry: true`.
 */
it("thc_s14_retries_coalesce_into_next_send", async () => {
  const { calls, port, settleLast } = harness();
  const { result } = renderHook(() => useThumbnails({ sessionId: "s14a", drivePort: port }));
  act(() => result.current.onVisibleEntriesChange([image("a"), image("b")]));
  expect(calls).toHaveLength(1);
  expect(calls[0]!.entries).toEqual([
    { entryId: "a", modifiedAt: null },
    { entryId: "b", modifiedAt: null },
  ]);
  settleLast([
    { entryId: "a", url: "https://sg-thumbnail-drive.mypikpak.com/a?sig=1&expire=9" },
    { entryId: "b", url: "https://sg-thumbnail-drive.mypikpak.com/b?sig=1&expire=9" },
  ]);
  await act(async () => {
    await Promise.resolve();
  });
  expect(thumbnailUrlCache.getUrl("s14a", "a", null)).toBeTruthy();

  const urlA = "https://sg-thumbnail-drive.mypikpak.com/a?sig=1&expire=9";
  // THC-S18 (a): the img.onerror of a direct tile is not a failure yet. The url
  // is dropped, nothing is re-requested, and 300 ms later the SAME url is back
  // in the cache (the tile re-mounts its <img> and the browser re-requests).
  act(() => {
    result.current.onThumbnailError("a", urlA);
  });
  expect(calls).toHaveLength(1);
  expect(thumbnailUrlCache.getUrl("s14a", "a", null)).toBeUndefined();
  act(() => {
    vi.advanceTimersByTime(300);
  });
  expect(thumbnailUrlCache.getUrl("s14a", "a", null)).toBe(urlA);
  expect(calls).toHaveLength(1);

  // The SECOND error of that url enters the THC-B11 retry path: the id leaves
  // inside a throttled send carrying retry:true, never as its own per-tile
  // request (the soft retry spent the previous window's leading edge, so this
  // send opens a new one).
  act(() => {
    result.current.onThumbnailError("a", urlA);
  });
  await act(async () => {
    for (let i = 0; i < 6; i++) await Promise.resolve();
  });
  expect(calls).toHaveLength(2);
  expect(calls[1]!.entries).toEqual([{ entryId: "a", modifiedAt: null, retry: true }]);

  // Scrolling in a new tile still goes through the throttle: ONE trailing send
  // at the 250 ms boundary carries it.
  act(() => result.current.onVisibleEntriesChange([image("a"), image("b"), image("c")]));
  expect(calls).toHaveLength(2);
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(calls).toHaveLength(3);
  expect(calls[2]!.entries).toEqual([{ entryId: "c", modifiedAt: null }]);
});

/** Two failed tiles in one throttle window => one coalesced retry send. */
it("thc_s14_multiple_failures_leave_in_one_send", async () => {
  const { calls, port, settleLast } = harness();
  const { result } = renderHook(() => useThumbnails({ sessionId: "s14b", drivePort: port }));
  act(() => result.current.onVisibleEntriesChange([image("a"), image("b")]));
  settleLast([
    { entryId: "a", url: "https://cdn.invalid/a" },
    { entryId: "b", url: "https://cdn.invalid/b" },
  ]);
  await act(async () => {
    await Promise.resolve();
  });
  const urlA = "https://cdn.invalid/a";
  const urlB = "https://cdn.invalid/b";
  // THC-S18 (a): both direct tiles soft-reload their own url; no send leaves.
  act(() => result.current.onThumbnailError("a", urlA));
  act(() => result.current.onThumbnailError("b", urlB));
  expect(calls).toHaveLength(1);
  act(() => {
    vi.advanceTimersByTime(300);
  });
  expect(thumbnailUrlCache.getUrl("s14b", "a", null)).toBe(urlA);
  expect(thumbnailUrlCache.getUrl("s14b", "b", null)).toBe(urlB);
  // A settled send for a new tile reopens the throttle window, so the two real
  // failures below coalesce into ONE send.
  act(() => result.current.onVisibleEntriesChange([image("a"), image("b"), image("c")]));
  settleLast([{ entryId: "c", url: "https://cdn.invalid/c" }]);
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(calls).toHaveLength(2);
  act(() => result.current.onThumbnailError("a", urlA));
  act(() => result.current.onThumbnailError("b", urlB));
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(calls).toHaveLength(3);
  expect(calls[2]!.entries).toEqual([
    { entryId: "a", modifiedAt: null, retry: true },
    { entryId: "b", modifiedAt: null, retry: true },
  ]);
});

/**
 * THC-S14 guard: the img_error diag line names the entry only — a signed URL
 * must never enter a UI diag line (THC-B08).
 */
it("thc_s14_img_error_diag_never_contains_a_url", async () => {
  const { port, settleLast } = harness();
  const lines: string[] = [];
  const listener = (event: Event) => {
    const detail = (event as CustomEvent<{ source: string; message: string }>).detail;
    if (detail.source === "thumb") lines.push(detail.message);
  };
  window.addEventListener("mypikpak:diag", listener);
  try {
    const { result } = renderHook(() => useThumbnails({ sessionId: "s14c", drivePort: port }));
    act(() => result.current.onVisibleEntriesChange([image("a")]));
    settleLast([{ entryId: "a", url: "https://sg-thumbnail-drive.mypikpak.com/a?sig=secret&expire=9" }]);
    await act(async () => {
      await Promise.resolve();
    });
    act(() => {
      result.current.onThumbnailError("a", "https://sg-thumbnail-drive.mypikpak.com/a?sig=secret&expire=9");
    });
    expect(lines.length).toBeGreaterThan(0);
    for (const line of lines) {
      expect(line).not.toContain("http");
    }
    expect(lines.some((line) => line.includes("img_error entry=a"))).toBe(true);
  } finally {
    window.removeEventListener("mypikpak:diag", listener);
  }
});
