import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { canonicalModifiedAt, thumbnailUrlCache } from "../../src/components/thumbnailUrlCache";
import { useThumbnails } from "../../src/components/useThumbnails";
import type { ThumbnailPort } from "../../src/components/useThumbnails";
import type { CollectionEntry } from "../../src/components";

/**
 * THC-S16d: the local snapshot formats modified_at as UTC `…Z` while the
 * network page carries the server's own offset string. One canonical
 * epoch-milliseconds form must make both the same cache key, so a network
 * page refresh never re-requests tiles the first screen already painted.
 */

const UTC = "2025-10-03T02:44:47.889Z";
const CST = "2025-10-03T10:44:47.889+08:00";
const CANONICAL = "1759459487889";

const image = (id: string, modifiedAt: string): CollectionEntry => ({
  id,
  name: id,
  kind: "file",
  category: "image",
  sizeLabel: "",
  modifiedLabel: "",
  modifiedAt,
});

beforeEach(() => thumbnailUrlCache.reset());
afterEach(() => vi.useRealTimers());

it("thc_s16d_same_instant_different_format_is_one_cache_entry", () => {
  expect(canonicalModifiedAt(UTC)).toBe(CANONICAL);
  expect(canonicalModifiedAt(CST)).toBe(CANONICAL);
  expect(canonicalModifiedAt(CANONICAL)).toBe(CANONICAL);
  expect(canonicalModifiedAt(null)).toBeNull();
  expect(canonicalModifiedAt(undefined)).toBeNull();

  thumbnailUrlCache.useSession("s16d-key");
  thumbnailUrlCache.setUrl("s16d-key", "photo", UTC, "http://mypikpak-thumb.localhost/handle-photo");
  // The network-page form of the same instant hits the very same entry.
  expect(thumbnailUrlCache.getUrl("s16d-key", "photo", CST)).toBe("http://mypikpak-thumb.localhost/handle-photo");
  expect(thumbnailUrlCache.getUrl("s16d-key", "photo", CANONICAL)).toBe("http://mypikpak-thumb.localhost/handle-photo");
  expect(thumbnailUrlCache.hasUrl("s16d-key", "photo", CST)).toBe(true);
  // A different instant stays a different entry.
  expect(thumbnailUrlCache.hasUrl("s16d-key", "photo", "2025-10-04T02:44:47.889Z")).toBe(false);
  // One error drop clears the entry for every format of it.
  thumbnailUrlCache.dropUrl("s16d-key", "photo");
  expect(thumbnailUrlCache.getUrl("s16d-key", "photo", UTC)).toBeUndefined();
});

it("thc_s16d_network_page_does_not_rerequest_loaded_tiles", async () => {
  vi.useFakeTimers();
  const calls: { entryId: string; modifiedAt: string | null }[][] = [];
  const requestThumbnailHandles = vi.fn(async ({ entries }: { entries: { entryId: string; modifiedAt: string | null }[] }) => {
    calls.push(entries);
    return entries.map((entry) => ({ entryId: entry.entryId, url: `http://mypikpak-thumb.localhost/${entry.entryId}` }));
  });
  const port = { requestThumbnailHandles } as unknown as ThumbnailPort;
  const { result } = renderHook(() => useThumbnails({ sessionId: "s16d-net", drivePort: port }));
  await act(async () => {
    result.current.onVisibleEntriesChange([image("photo", UTC)]);
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(calls).toHaveLength(1);
  // The handles DTO carries the canonical form, not the raw snapshot string.
  expect(calls[0]).toEqual([{ entryId: "photo", modifiedAt: CANONICAL }]);
  expect(result.current.thumbnailUrls.get("photo")).toBe("http://mypikpak-thumb.localhost/photo");

  // The network page arrives for the same instant in the server's own format.
  // Advancing past the THC-B18 throttle window proves no trailing send is armed.
  act(() => {
    result.current.onVisibleEntriesChange([image("photo", CST)]);
    vi.advanceTimersByTime(250);
  });
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(1);
  expect(result.current.thumbnailUrls.get("photo")).toBe("http://mypikpak-thumb.localhost/photo");
});

it("thc_s16d_unparseable_modified_at_kept_verbatim", async () => {
  vi.useFakeTimers();
  expect(canonicalModifiedAt("not-a-date")).toBe("not-a-date");
  expect(canonicalModifiedAt("")).toBe("");
  expect(canonicalModifiedAt("2025-13-45T99:00:00Z")).toBe("2025-13-45T99:00:00Z");

  const calls: { entryId: string; modifiedAt: string | null }[][] = [];
  const requestThumbnailHandles = vi.fn(async ({ entries }: { entries: { entryId: string; modifiedAt: string | null }[] }) => {
    calls.push(entries);
    return entries.map((entry) => ({ entryId: entry.entryId, url: `http://mypikpak-thumb.localhost/${entry.entryId}` }));
  });
  const port = { requestThumbnailHandles } as unknown as ThumbnailPort;
  const { result } = renderHook(() => useThumbnails({ sessionId: "s16d-raw", drivePort: port }));
  await act(async () => {
    result.current.onVisibleEntriesChange([image("weird", "not-a-date")]);
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(calls).toHaveLength(1);
  expect(calls[0]).toEqual([{ entryId: "weird", modifiedAt: "not-a-date" }]);

  // A different unparseable string is a different key (no accidental merge).
  act(() => {
    result.current.onVisibleEntriesChange([image("weird", "also-not-a-date")]);
    vi.advanceTimersByTime(250);
  });
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(2);
  expect(calls[1]).toEqual([{ entryId: "weird", modifiedAt: "also-not-a-date" }]);
  expect(result.current.thumbnailUrls.get("weird")).toBe("http://mypikpak-thumb.localhost/weird");
});
