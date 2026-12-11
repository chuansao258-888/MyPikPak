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

type Handles = { entryId: string; url: string }[];
type HandlesEntry = { entryId: string; modifiedAt: string | null; retry?: boolean; upgrade?: boolean };
type HandlesInput = { expectedSessionId: string; entries: HandlesEntry[] };

const handleUrl = (id: string) => `http://mypikpak-thumb.localhost/handle-${id}`;
const directUrl = (id: string) => `https://cdn.invalid/${id}?sig=x&expire=9`;
const handlesOf = (...ids: string[]): Handles => ids.map((entryId) => ({ entryId, url: handleUrl(entryId) }));

function harness() {
  const calls: HandlesInput[] = [];
  const resolvers: ((value: Handles) => void)[] = [];
  const requestThumbnailHandles = vi.fn((input: HandlesInput) => {
    calls.push(input);
    return new Promise<Handles>((resolve) => {
      resolvers.push(resolve);
    });
  });
  const cancelThumbnails = vi.fn(async () => {});
  const port = { requestThumbnailHandles, cancelThumbnails } as unknown as ThumbnailPort;
  const settle = async (index: number, handles: Handles) => {
    act(() => {
      resolvers[index]?.(handles);
    });
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    });
  };
  const flush = async () => {
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
  };
  return { calls, port, cancelThumbnails, settle, flush };
}

/** Issue handles for the visible tiles and advance past the 600 ms upgrade deadline. */
async function armUpgrades(
  h: ReturnType<typeof harness>,
  result: { current: ReturnType<typeof useThumbnails> },
  ids: string[],
) {
  act(() => result.current.onVisibleEntriesChange(ids.map(image)));
  await h.settle(0, handlesOf(...ids));
  act(() => {
    vi.advanceTimersByTime(300);
    vi.advanceTimersByTime(300);
  });
  await h.flush();
}

/**
 * THC-S16: a tile that received a handle URL and has not fired onLoad 600 ms
 * after issue leaves exactly one upgrade:true ask; after its answer the
 * once-marker prevents another ask for the view.
 */
it("thc_s16_unloaded_handle_tile_upgrades_once_after_600ms", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16a", drivePort: h.port, upgrade: true }),
  );
  await armUpgrades(h, result, ["a", "b"]);
  expect(h.calls).toHaveLength(2);
  expect(h.calls[1]!.entries).toEqual([
    { entryId: "a", modifiedAt: null, upgrade: true },
    { entryId: "b", modifiedAt: null, upgrade: true },
  ]);
  // Answer without a Direct entry (Remote): markers consumed, tiles keep
  // their handles, and no further ask for this view.
  await h.settle(1, []);
  expect(thumbnailUrlCache.getUrl("s16a", "a", null)).toBe(handleUrl("a"));
  act(() => {
    vi.advanceTimersByTime(3_000);
  });
  await h.flush();
  expect(h.calls).toHaveLength(2);
});

/** THC-S16: a tile that fired onThumbnailLoad is never asked to upgrade. */
it("thc_s16_loaded_tile_never_upgrades", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16b", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await h.settle(0, handlesOf("a"));
  act(() => result.current.onThumbnailLoad("a"));
  act(() => {
    vi.advanceTimersByTime(3_000);
  });
  await h.flush();
  expect(h.calls).toHaveLength(1);
  expect(h.calls[0]!.entries.every((entry) => !entry.upgrade)).toBe(true);
});

/**
 * THC-S16 (PR-1/PR-4): the swap happens only for an upgrade answered Direct
 * and is written as the tile's URL; the answer issues NO cancelThumbnails
 * (the Rust fetch is left to finish into the disk cache). A tile answered
 * without an entry keeps its handle.
 */
it("thc_s16_upgrade_swaps_only_on_direct_and_cancels", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16c", drivePort: h.port, upgrade: true }),
  );
  await armUpgrades(h, result, ["a", "b"]);
  expect(h.calls).toHaveLength(2);
  await h.settle(1, [{ entryId: "a", url: directUrl("a") }]);
  expect(thumbnailUrlCache.getUrl("s16c", "a", null)).toBe(directUrl("a"));
  expect(thumbnailUrlCache.getUrl("s16c", "b", null)).toBe(handleUrl("b"));
  expect(h.cancelThumbnails).not.toHaveBeenCalled();
});

/**
 * THC-S16 (PR-1): the tile loaded while the upgrade ask was in flight => the
 * answer is ignored, no swap, and the marker is still consumed.
 */
it("thc_s16_swap_skipped_when_loaded_before_answer", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16d", drivePort: h.port, upgrade: true }),
  );
  await armUpgrades(h, result, ["a"]);
  expect(h.calls).toHaveLength(2);
  act(() => result.current.onThumbnailLoad("a"));
  await h.settle(1, [{ entryId: "a", url: directUrl("a") }]);
  expect(thumbnailUrlCache.getUrl("s16d", "a", null)).toBe(handleUrl("a"));
  act(() => {
    vi.advanceTimersByTime(3_000);
  });
  await h.flush();
  expect(h.calls).toHaveLength(2);
});

/**
 * THC-S16 (PR-3a/PR-5): upgrade ids ride the next THC-B18 throttled send
 * (no extra request of their own) and are placed AFTER the normal entries.
 */
it("thc_s16_upgrade_ids_coalesce_into_throttled_send", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16e", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await h.settle(0, handlesOf("a"));
  // t=450: a new tile leaves a send now; the upgrade deadline (600) is not
  // reached yet, so no upgrade entry rides along.
  act(() => {
    vi.advanceTimersByTime(450);
  });
  act(() => result.current.onVisibleEntriesChange([image("a"), image("c")]));
  expect(h.calls).toHaveLength(2);
  expect(h.calls[1]!.entries).toEqual([{ entryId: "c", modifiedAt: null }]);
  await h.settle(1, handlesOf("c"));
  // t=600: the tick arms "a"; the throttle defers it to t=700. t=650: "d"
  // scrolls in. The t=700 send carries the new tile AND the upgrade in ONE
  // coalesced batch, the upgrade last.
  act(() => {
    vi.advanceTimersByTime(150);
  });
  act(() => result.current.onVisibleEntriesChange([image("a"), image("c"), image("d")]));
  act(() => {
    vi.advanceTimersByTime(100);
  });
  await h.flush();
  expect(h.calls).toHaveLength(3);
  expect(h.calls[2]!.entries).toEqual([
    { entryId: "d", modifiedAt: null },
    { entryId: "a", modifiedAt: null, upgrade: true },
  ]);
});

/** THC-S16 (PR-2): a hook without the opt-in (HistoryPage, useWorkCover) never upgrades. */
it("thc_s16_consumer_without_onload_never_upgrades", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16f", drivePort: h.port }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a"), image("b")]));
  await h.settle(0, handlesOf("a", "b"));
  act(() => {
    vi.advanceTimersByTime(3_000);
  });
  await h.flush();
  expect(h.calls).toHaveLength(1);
  expect(h.calls[0]!.entries.every((entry) => !entry.upgrade)).toBe(true);
});

/**
 * THC-S16 (PR-3): the once-marker is per view. Switching the scope resets it
 * with retried, so a folder revisit may upgrade the same tile again.
 */
it("thc_s16_marker_resets_on_folder_revisit", async () => {
  const h = harness();
  const { result, rerender } = renderHook(
    ({ scope }: { scope: number }) =>
      useThumbnails({ sessionId: "s16g", drivePort: h.port, scope, upgrade: true }),
    { initialProps: { scope: 1 } },
  );
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await h.settle(0, handlesOf("a"));
  act(() => {
    vi.advanceTimersByTime(600);
  });
  await h.flush();
  expect(h.calls).toHaveLength(2);
  expect(h.calls[1]!.entries).toEqual([{ entryId: "a", modifiedAt: null, upgrade: true }]);
  await h.settle(1, []);
  // Leave and come back (THC-S14 keeps the cached handle URL across the switch).
  rerender({ scope: 2 });
  act(() => result.current.onVisibleEntriesChange([]));
  rerender({ scope: 1 });
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  // The URL cache still holds the tile: force a fresh handle answer (the
  // revisited view re-requests after the S14 URL drop).
  thumbnailUrlCache.dropUrl("s16g", "a");
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await h.flush();
  expect(h.calls).toHaveLength(3);
  await h.settle(2, handlesOf("a"));
  act(() => {
    vi.advanceTimersByTime(600);
  });
  await h.flush();
  expect(h.calls).toHaveLength(4);
  expect(h.calls[3]!.entries).toEqual([{ entryId: "a", modifiedAt: null, upgrade: true }]);
});

/**
 * THC-S16 (PR-5): an upgrade entry bypasses the hasUrl / still-cached filters
 * — the tile's handle URL IS cached, and it must still leave with the flag.
 */
it("thc_s16_upgrade_entry_survives_cached_filter", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16h", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await h.settle(0, handlesOf("a"));
  expect(thumbnailUrlCache.hasUrl("s16h", "a", null)).toBe(true);
  act(() => {
    vi.advanceTimersByTime(600);
  });
  await h.flush();
  expect(h.calls).toHaveLength(2);
  expect(h.calls[1]!.entries).toEqual([{ entryId: "a", modifiedAt: null, upgrade: true }]);
});

/**
 * THC-S16 (PR-5): upgrades fill only the room left under the host's 500-entry
 * cap; the overflow stays pending for the next send.
 */
it("thc_s16_cap_keeps_overflow_upgrades_pending", async () => {
  const h = harness();
  const ids = Array.from({ length: 501 }, (_, i) => `t${i}`);
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16i", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange(ids.map(image)));
  await h.settle(0, handlesOf(...ids));
  act(() => {
    vi.advanceTimersByTime(600);
  });
  await h.flush();
  expect(h.calls).toHaveLength(2);
  expect(h.calls[1]!.entries).toHaveLength(500);
  expect(h.calls[1]!.entries.every((entry) => entry.upgrade === true)).toBe(true);
  expect(h.calls[1]!.entries[499]!.entryId).toBe("t499");
  await h.settle(1, []);
  // The 501st id stayed pending and leaves on the next send.
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  expect(h.calls).toHaveLength(3);
  expect(h.calls[2]!.entries).toEqual([{ entryId: "t500", modifiedAt: null, upgrade: true }]);
});

/**
 * THC-S16 (PR-4/PR-6): after an upgrade swap the S14 retry flow is intact —
 * the swap itself issued no cancel, and the failed swapped tile joins the
 * next send with retry:true.
 */
it("thc_s16_retry_after_swap_is_not_cancelled", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16j", drivePort: h.port, upgrade: true }),
  );
  await armUpgrades(h, result, ["a"]);
  await h.settle(1, [{ entryId: "a", url: directUrl("a") }]);
  expect(thumbnailUrlCache.getUrl("s16j", "a", null)).toBe(directUrl("a"));
  expect(h.cancelThumbnails).not.toHaveBeenCalled();
  // The Direct tile fails later: the S14 path (coalesced retry) continues.
  act(() => result.current.onThumbnailError("a", directUrl("a")));
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await h.flush();
  const last = h.calls[h.calls.length - 1]!;
  expect(last.entries).toEqual([{ entryId: "a", modifiedAt: null, retry: true }]);
});
