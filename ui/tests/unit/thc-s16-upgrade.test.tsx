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

/** Issue handles for the visible tiles and advance past the 400 ms first schedule step. */
async function armUpgrades(
  h: ReturnType<typeof harness>,
  result: { current: ReturnType<typeof useThumbnails> },
  ids: string[],
) {
  act(() => result.current.onVisibleEntriesChange(ids.map(image)));
  await h.settle(0, handlesOf(...ids));
  act(() => {
    vi.advanceTimersByTime(400);
  });
  await h.flush();
}

/**
 * THC-S16b (amends the S16 once-per-view rule) + THC-S17 (denser steps): a tile
 * that received a handle URL and has not fired onLoad is asked again on the
 * schedule 400 / 700 / 1000 / 1500 / 3000 ms after the handle issue time. A
 * Remote answer keeps the issue time and the next step applies; a Direct answer
 * ends the schedule for the view.
 */
it("thc_s16_unloaded_handle_tile_upgrades_on_schedule_until_direct", async () => {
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
  // Remote answer (no entry): tiles keep their handles and the schedule
  // continues — the second ask fires at 700 ms after the issue time.
  await h.settle(1, []);
  expect(thumbnailUrlCache.getUrl("s16a", "a", null)).toBe(handleUrl("a"));
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  expect(h.calls).toHaveLength(3);
  expect(h.calls[2]!.entries).toEqual([
    { entryId: "a", modifiedAt: null, upgrade: true },
    { entryId: "b", modifiedAt: null, upgrade: true },
  ]);
  // Direct answer: swap, the schedule ends, no further ask for this view.
  await h.settle(2, [
    { entryId: "a", url: directUrl("a") },
    { entryId: "b", url: directUrl("b") },
  ]);
  expect(thumbnailUrlCache.getUrl("s16a", "a", null)).toBe(directUrl("a"));
  expect(thumbnailUrlCache.getUrl("s16a", "b", null)).toBe(directUrl("b"));
  act(() => {
    vi.advanceTimersByTime(5_000);
  });
  await h.flush();
  expect(h.calls).toHaveLength(3);
});

/**
 * THC-S17 (option c): the first ask fires on the 400 ms step, not the old
 * 600 ms one, so a folder whose links land around 0.6-0.7 s still upgrades on
 * the first screen.
 */
it("thc_s17_first_ask_at_400ms", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s17a", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await h.settle(0, handlesOf("a"));
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  expect(h.calls).toHaveLength(1); // no ask before the 400 ms step
  act(() => {
    vi.advanceTimersByTime(100);
  });
  await h.flush();
  expect(h.calls).toHaveLength(2); // t=400 ask 0
  expect(h.calls[1]!.entries).toEqual([{ entryId: "a", modifiedAt: null, upgrade: true }]);
});

/**
 * THC-S16b: non-Direct answers never overwrite the issue time, so the asks
 * fire at 400 / 700 / 1000 / 1500 ms after the handle was issued (not one
 * step after each answer), and the Direct answer on a step swaps the tile.
 */
it("thc_s16b_upgrade_retries_at_schedule_until_direct", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16b1", drivePort: h.port, upgrade: true }),
  );
  await armUpgrades(h, result, ["a"]); // ask 0 at t=400
  expect(h.calls).toHaveLength(2);
  await h.settle(1, []); // t=400: Remote => next deadline stays 700 from issue
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  expect(h.calls).toHaveLength(3); // t=700 ask 1 (not t=800 = 400 after the answer)
  await h.settle(2, []); // Remote => next deadline 1000 from issue
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  expect(h.calls).toHaveLength(4); // t=1000 ask 2
  await h.settle(3, []); // Remote => next deadline 1500 from issue
  act(() => {
    vi.advanceTimersByTime(400);
  });
  await h.flush();
  expect(h.calls).toHaveLength(4); // t=1400: below the 1500 ms deadline
  act(() => {
    vi.advanceTimersByTime(200);
  });
  await h.flush();
  expect(h.calls).toHaveLength(5); // t=1600 ask 3
  expect(h.calls[4]!.entries).toEqual([{ entryId: "a", modifiedAt: null, upgrade: true }]);
  await h.settle(4, [{ entryId: "a", url: directUrl("a") }]);
  expect(thumbnailUrlCache.getUrl("s16b1", "a", null)).toBe(directUrl("a"));
});

/**
 * THC-S16b + THC-S17 (5 schedule steps): after five asks without a Direct
 * answer the tile stops and the entry is forgotten; the URL cache still holds
 * the handle.
 */
it("thc_s16b_stops_after_five_asks", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16b2", drivePort: h.port, upgrade: true }),
  );
  await armUpgrades(h, result, ["a"]); // ask 0 at t=400
  await h.settle(1, []);
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  expect(h.calls).toHaveLength(3); // ask 1 at t=700
  await h.settle(2, []);
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  expect(h.calls).toHaveLength(4); // ask 2 at t=1000
  await h.settle(3, []);
  act(() => {
    vi.advanceTimersByTime(500);
  });
  await h.flush();
  expect(h.calls).toHaveLength(5); // ask 3 at t=1500
  await h.settle(4, []);
  act(() => {
    vi.advanceTimersByTime(1_500);
  });
  await h.flush();
  expect(h.calls).toHaveLength(6); // ask 4 at t=3000
  expect(h.calls[5]!.entries).toEqual([{ entryId: "a", modifiedAt: null, upgrade: true }]);
  await h.settle(5, []); // fifth Remote answer => forget the entry
  act(() => {
    vi.advanceTimersByTime(30_000);
  });
  await h.flush();
  expect(h.calls).toHaveLength(6);
  expect(thumbnailUrlCache.getUrl("s16b2", "a", null)).toBe(handleUrl("a"));
});

/**
 * THC-S16b: a tile that loads while the schedule is still running stops
 * retrying at once (issue time and attempt count are dropped on onLoad).
 */
it("thc_s16b_loaded_tile_stops_retrying", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16b3", drivePort: h.port, upgrade: true }),
  );
  await armUpgrades(h, result, ["a"]); // ask 0 at t=400
  await h.settle(1, []); // Remote answer: schedule would continue at t=700
  act(() => result.current.onThumbnailLoad("a"));
  act(() => {
    vi.advanceTimersByTime(10_000);
  });
  await h.flush();
  expect(h.calls).toHaveLength(2);
  expect(h.calls.slice(1).every((call) => call.entries.some((entry) => entry.upgrade))).toBe(true);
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
 * answer is ignored, no swap, and the schedule is still resolved (forgotten).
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
  // t=300: a new tile leaves a send now; the first upgrade deadline (400) is
  // not reached yet, so no upgrade entry rides along.
  act(() => {
    vi.advanceTimersByTime(300);
  });
  act(() => result.current.onVisibleEntriesChange([image("a"), image("c")]));
  expect(h.calls).toHaveLength(2);
  expect(h.calls[1]!.entries).toEqual([{ entryId: "c", modifiedAt: null }]);
  await h.settle(1, handlesOf("c"));
  // t=400: the tick arms "a"; the throttle defers it to t=550. t=450: "d"
  // scrolls in. The t=550 send carries the new tile AND the upgrade in ONE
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
 * THC-S16b: the upgrade schedule state is per view. Switching the scope resets
 * the attempt counts with retried, so a folder revisit may upgrade the same
 * tile again.
 */
it("thc_s16_schedule_resets_on_folder_revisit", async () => {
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
  // The 501st id stayed pending and leaves on the t=650 throttled send (the
  // t=400 send reopened the 250 ms window). Asserted before the next schedule
  // step (t=700) re-arms the 500 tiles that were answered Remote.
  act(() => {
    vi.advanceTimersByTime(50);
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
  // THC-S18 (a): the first error of a Direct url only re-loads that url — no
  // request leaves and the url comes back into the cache at +300 ms.
  const callsBefore = h.calls.length;
  act(() => result.current.onThumbnailError("a", directUrl("a")));
  act(() => {
    vi.advanceTimersByTime(300);
  });
  expect(thumbnailUrlCache.getUrl("s16j", "a", null)).toBe(directUrl("a"));
  // The soft retry issued no retry request of its own (upgrade asks may ride).
  expect(h.calls.slice(callsBefore).every((call) => call.entries.every((e) => !e.retry))).toBe(true);
  // The SECOND error of that url is a failure: the S14 path (coalesced retry)
  // continues.
  act(() => result.current.onThumbnailError("a", directUrl("a")));
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await h.flush();
  const retrySend = h.calls
    .slice(callsBefore)
    .find((call) => call.entries.some((e) => e.entryId === "a" && e.retry === true));
  expect(retrySend, JSON.stringify(h.calls.slice(callsBefore))).toBeDefined();
});

/**
 * THC-B11(5) regression (live 2026-12-11: one thumbnail-less tile errored every
 * ~250 ms for the whole visit): after its one retry fails, the tile stays on its
 * icon for this view — the 100 ms upgrade tick must not re-send it.
 */
it("thc_b11_failed_retry_is_not_resent_by_the_upgrade_tick", async () => {
  const h = harness();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16loop", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("x")]));
  await h.settle(0, handlesOf("x"));
  // First error → the one retry joins the next throttled send.
  act(() => result.current.onThumbnailError("x", handleUrl("x")));
  act(() => {
    vi.advanceTimersByTime(300);
  });
  await h.flush();
  const retrySend = h.calls.findIndex((call) => call.entries.some((e) => e.entryId === "x" && e.retry));
  expect(retrySend).toBeGreaterThan(0);
  await h.settle(retrySend, handlesOf("x"));
  // The retried handle fails too: no further request for this view.
  act(() => result.current.onThumbnailError("x", handleUrl("x")));
  const before = h.calls.length;
  act(() => {
    vi.advanceTimersByTime(5_000);
  });
  await h.flush();
  expect(h.calls.length).toBe(before);
});
