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

let stopCapture: (() => void) | undefined;
afterEach(() => {
  stopCapture?.();
  stopCapture = undefined;
  vi.useRealTimers();
});

const image = (id: string): CollectionEntry => ({
  id,
  name: id,
  kind: "file",
  category: "image",
  sizeLabel: "",
  modifiedLabel: "",
});

type Handles = { entryId: string; url: string }[];

const handleUrl = (id: string) => `http://mypikpak-thumb.localhost/handle-${id}`;
const directUrl = (id: string) => `https://cdn.invalid/${id}?sig=x&expire=9`;
const handlesOf = (...ids: string[]): Handles => ids.map((entryId) => ({ entryId, url: handleUrl(entryId) }));

function harness() {
  const calls: { entries: { entryId: string }[] }[] = [];
  const resolvers: ((value: Handles) => void)[] = [];
  const requestThumbnailHandles = vi.fn((input: { entries: { entryId: string }[] }) => {
    calls.push(input);
    return new Promise<Handles>((resolve) => {
      resolvers.push(resolve);
    });
  });
  const port = {
    requestThumbnailHandles,
    cancelThumbnails: vi.fn(async () => {}),
  } as unknown as ThumbnailPort;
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
  return { calls, port, settle };
}

function captureDiag() {
  const lines: { level: string; message: string }[] = [];
  const listener = (event: Event) => {
    const detail = (event as CustomEvent<{ level?: string; source?: string; message?: string }>).detail;
    if (detail?.source === "thumb" && typeof detail.message === "string") {
      lines.push({ level: detail.level ?? "", message: detail.message });
    }
  };
  window.addEventListener("mypikpak:diag", listener);
  stopCapture = () => window.removeEventListener("mypikpak:diag", listener);
  return lines;
}

/** THC-S16c: once every first-screen tile fires onLoad, the screen emits exactly one line. */
it("thc_s16c_first_screen_line_after_all_loaded", async () => {
  const h = harness();
  const lines = captureDiag();
  const { result, unmount } = renderHook(() =>
    useThumbnails({ sessionId: "s16c1", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a"), image("b")]));
  await h.settle(0, handlesOf("a", "b"));
  act(() => {
    vi.advanceTimersByTime(100);
  });
  act(() => {
    result.current.onThumbnailLoad("a");
    result.current.onThumbnailLoad("b");
  });
  expect(lines.map((line) => line.message)).toEqual([
    "first_screen n=2 loaded=2 p50_ms=100 p90_ms=100 max_ms=100 direct=0 cached=2 timeout=0 left=0",
  ]);
  expect(lines[0]!.level).toBe("info");
  // The line is emitted once per screen: the deadline and the unmount add none.
  act(() => {
    vi.advanceTimersByTime(10_000);
  });
  act(() => unmount());
  expect(lines).toHaveLength(1);
});

/** THC-S16c: at 10 s after t0 the screen reports, counting the never-loaded tiles. */
it("thc_s16c_first_screen_line_on_timeout_counts_unloaded", async () => {
  const h = harness();
  const lines = captureDiag();
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "s16c2", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a1"), image("a2")]));
  await h.settle(0, handlesOf("a1", "a2"));
  act(() => {
    vi.advanceTimersByTime(100);
  });
  act(() => result.current.onThumbnailLoad("a1"));
  expect(lines).toHaveLength(0);
  act(() => {
    vi.advanceTimersByTime(9_900);
  });
  expect(lines.map((line) => line.message)).toEqual([
    "first_screen n=2 loaded=1 p50_ms=100 p90_ms=100 max_ms=100 direct=0 cached=1 timeout=1 left=0",
  ]);
  // A late load after the emitted screen adds nothing.
  act(() => result.current.onThumbnailLoad("a2"));
  expect(lines).toHaveLength(1);
});

/** THC-S16c / THC-B08: the line carries counts and integers only — never ids or URLs. */
it("thc_s16c_line_has_no_ids_or_urls", async () => {
  const h = harness();
  const lines = captureDiag();
  const { result, unmount } = renderHook(() =>
    useThumbnails({ sessionId: "s16c3", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("ent7x"), image("ent8x")]));
  await h.settle(0, [
    { entryId: "ent7x", url: directUrl("ent7x") },
    { entryId: "ent8x", url: handleUrl("ent8x") },
  ]);
  act(() => {
    vi.advanceTimersByTime(50);
  });
  act(() => {
    result.current.onThumbnailLoad("ent7x");
    result.current.onThumbnailLoad("ent8x");
  });
  expect(lines).toHaveLength(1);
  const line = lines[0]!.message;
  expect(line).toBe(
    "first_screen n=2 loaded=2 p50_ms=50 p90_ms=50 max_ms=50 direct=1 cached=1 timeout=0 left=0",
  );
  expect(line).toMatch(
    /^first_screen n=\d+ loaded=\d+ p50_ms=\d+ p90_ms=\d+ max_ms=\d+ direct=\d+ cached=\d+ timeout=\d+ left=\d+$/,
  );
  expect(line).not.toMatch(/ent7x|ent8x|mypikpak-thumb|cdn\.invalid|https?:/);
  act(() => unmount());
  expect(lines).toHaveLength(1);
});

/** THC-S16c: a view key change emits the old screen once and opens a fresh one. */
it("thc_s16c_new_key_starts_a_new_screen", async () => {
  const h = harness();
  const lines = captureDiag();
  const { result, rerender } = renderHook(
    ({ scope }: { scope: number }) =>
      useThumbnails({ sessionId: "s16c4", drivePort: h.port, scope, upgrade: true }),
    { initialProps: { scope: 1 } },
  );
  act(() => result.current.onVisibleEntriesChange([image("t1")]));
  rerender({ scope: 2 });
  act(() => result.current.onVisibleEntriesChange([image("t2")]));
  expect(lines.map((line) => line.message)).toEqual([
    "first_screen n=1 loaded=0 p50_ms=0 p90_ms=0 max_ms=0 direct=0 cached=0 timeout=0 left=1",
  ]);
  act(() => result.current.onThumbnailLoad("t2"));
  expect(lines).toHaveLength(2);
  expect(lines[1]!.message).toContain("first_screen n=1 loaded=1");
  expect(lines[1]!.message).toContain("timeout=0");
});

/** QR-D4: leaving before the 10 s deadline reports the unloaded tiles as left, not timeout. */
it("qr_d4_leaving_early_is_not_a_timeout", () => {
  const h = harness();
  const lines = captureDiag();
  const { result, unmount } = renderHook(() =>
    useThumbnails({ sessionId: "qr-d4", drivePort: h.port, upgrade: true }),
  );
  act(() => result.current.onVisibleEntriesChange([image("a"), image("b")]));
  act(() => {
    vi.advanceTimersByTime(100);
  });
  act(() => result.current.onThumbnailLoad("a"));
  act(() => unmount());
  expect(lines.map((line) => line.message)).toEqual([
    "first_screen n=2 loaded=1 p50_ms=100 p90_ms=100 max_ms=100 direct=0 cached=0 timeout=0 left=1",
  ]);
});
