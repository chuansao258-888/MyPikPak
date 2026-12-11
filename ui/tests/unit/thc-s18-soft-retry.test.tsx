import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useThumbnails } from "../../src/components/useThumbnails";
import type { ThumbnailPort } from "../../src/components/useThumbnails";
import { thumbnailUrlCache } from "../../src/components/thumbnailUrlCache";
import type { CollectionEntry } from "../../src/components";

/**
 * THC-S18 (a, plan `thumb-scroll-latency.md` S18): direct tiles error in bursts
 * that are transient renderer connection failures — the same link probes 200.
 * The first error of a direct URL therefore re-loads that URL once instead of
 * dropping the tile to its icon and reporting the link dead.
 */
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

const directUrl = (id: string) => `https://sg-thumbnail-drive.mypikpak.com/${id}?sig=x&expire=9`;
const handleUrl = (id: string) => `http://mypikpak-thumb.localhost/${id}`;

type HandlesInput = {
  expectedSessionId: string;
  entries: { entryId: string; modifiedAt: string | null; retry?: boolean }[];
};

function harness(session: string, answers: { entryId: string; url: string }[]) {
  const calls: HandlesInput[] = [];
  const cancelThumbnails = vi.fn(async () => {});
  const requestThumbnailHandles = vi.fn(async (input: HandlesInput) => {
    calls.push(input);
    return answers;
  });
  const port = { requestThumbnailHandles, cancelThumbnails } as unknown as ThumbnailPort;
  return { calls, port, cancelThumbnails, session };
}

const flush = async () => {
  for (let i = 0; i < 4; i++) await Promise.resolve();
};

/** One soft re-load of the SAME direct URL, and nothing else. */
it("thc_s18_direct_error_soft_retries_same_url_once", async () => {
  const h = harness("s18a", [{ entryId: "a", url: directUrl("a") }]);
  const { result } = renderHook(() => useThumbnails({ sessionId: "s18a", drivePort: h.port }));
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await act(flush);
  expect(thumbnailUrlCache.getUrl("s18a", "a", null)).toBe(directUrl("a"));
  const sends = h.calls.length;

  act(() => result.current.onThumbnailError("a", directUrl("a")));
  // No request, no cancel: the tile is only on its icon for 300 ms.
  expect(h.calls).toHaveLength(sends);
  expect(h.cancelThumbnails).not.toHaveBeenCalled();
  expect(thumbnailUrlCache.getUrl("s18a", "a", null)).toBeUndefined();

  act(() => {
    vi.advanceTimersByTime(300);
  });
  expect(thumbnailUrlCache.getUrl("s18a", "a", null)).toBe(directUrl("a"));
  expect(h.calls).toHaveLength(sends);
});

/** The second error of that URL is a real failure: the THC-B11 retry path. */
it("thc_s18_second_direct_error_enters_retry_path", async () => {
  const h = harness("s18b", [{ entryId: "a", url: directUrl("a") }]);
  const { result } = renderHook(() => useThumbnails({ sessionId: "s18b", drivePort: h.port }));
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await act(flush);
  const sends = h.calls.length;

  act(() => result.current.onThumbnailError("a", directUrl("a")));
  act(() => {
    vi.advanceTimersByTime(300);
  });
  expect(h.calls).toHaveLength(sends);

  act(() => result.current.onThumbnailError("a", directUrl("a")));
  // The retry path: the tile stays dropped and the id joins a send with
  // retry:true (THC-S14 PR-3a), behind the cancel barrier.
  expect(thumbnailUrlCache.getUrl("s18b", "a", null)).toBeUndefined();
  expect(h.cancelThumbnails).toHaveBeenCalledWith({ expectedSessionId: "s18b", entryIds: ["a"] });
  await act(flush);
  const retrySend = h.calls.slice(sends).find((call) =>
    call.entries.some((entry) => entry.entryId === "a" && entry.retry === true),
  );
  expect(retrySend, JSON.stringify(h.calls.slice(sends))).toBeDefined();
});

/** A handle URL never soft-retries: its first error is already a failure. */
it("thc_s18_handle_error_has_no_soft_retry", async () => {
  const h = harness("s18c", [{ entryId: "a", url: handleUrl("a") }]);
  const { result } = renderHook(() => useThumbnails({ sessionId: "s18c", drivePort: h.port }));
  act(() => result.current.onVisibleEntriesChange([image("a")]));
  await act(flush);
  const sends = h.calls.length;

  act(() => result.current.onThumbnailError("a", handleUrl("a")));
  // No soft re-load: the tile drops to its icon at once and stays there until
  // the retry answer arrives.
  expect(thumbnailUrlCache.getUrl("s18c", "a", null)).toBeUndefined();
  expect(h.cancelThumbnails).toHaveBeenCalledWith({ expectedSessionId: "s18c", entryIds: ["a"] });
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(flush);
  expect(
    h.calls.slice(sends).some((call) => call.entries.some((e) => e.entryId === "a" && e.retry)),
    JSON.stringify(h.calls.slice(sends)),
  ).toBe(true);
});

/** The diag line says which plane failed and whether it was a soft retry. */
it("thc_s18_img_error_diag_names_kind_and_soft_without_a_url", async () => {
  const h = harness("s18d", [
    { entryId: "a", url: directUrl("a") },
    { entryId: "b", url: handleUrl("b") },
  ]);
  const lines: string[] = [];
  const listener = (event: Event) => {
    const detail = (event as CustomEvent<{ source: string; message: string }>).detail;
    if (detail.source === "thumb") lines.push(detail.message);
  };
  window.addEventListener("mypikpak:diag", listener);
  try {
    const { result } = renderHook(() => useThumbnails({ sessionId: "s18d", drivePort: h.port }));
    act(() => result.current.onVisibleEntriesChange([image("a"), image("b")]));
    await act(flush);
    act(() => result.current.onThumbnailError("a", directUrl("a")));
    act(() => result.current.onThumbnailError("a", directUrl("a")));
    act(() => result.current.onThumbnailError("b", handleUrl("b")));
    const errors = lines.filter((line) => line.startsWith("img_error"));
    expect(errors).toEqual([
      "img_error entry=a retried=false in_targets=true kind=direct soft=1",
      "img_error entry=a retried=false in_targets=true kind=direct soft=0",
      "img_error entry=b retried=false in_targets=true kind=handle soft=0",
    ]);
    for (const line of errors) expect(line).not.toContain("http");
  } finally {
    window.removeEventListener("mypikpak:diag", listener);
  }
});
