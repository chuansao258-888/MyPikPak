import { act, fireEvent, render, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FileCard, type CollectionEntry } from "../../src/components/FileCard";
import { useThumbnails } from "../../src/features/files/hooks/useThumbnails";
import { THUMBNAIL_URL_CACHE_CAPACITY, thumbnailUrlCache } from "../../src/features/files/hooks/thumbnailUrlCache";
import type { DrivePort } from "../../src/features/files/state/types";

const image = (id: string, modifiedAt = "2026-12-04T00:00:00Z"): CollectionEntry => ({
  id,
  name: `${id}.jpg`,
  kind: "file",
  category: "image",
  sizeLabel: "1 KB",
  modifiedLabel: "today",
  modifiedAt,
});

const portWith = (requestThumbnailHandles: DrivePort["requestThumbnailHandles"]): DrivePort =>
  ({ listDirectory: vi.fn(), requestThumbnailHandles }) as unknown as DrivePort;

beforeEach(() => thumbnailUrlCache.reset());
afterEach(() => vi.useRealTimers());

it("thc_b11_lru_bounded_and_cleared_on_session_change", async () => {
  const items = Array.from({ length: THUMBNAIL_URL_CACHE_CAPACITY + 10 }, (_, index) => image(`e-${index}`));
  const requestThumbnailHandles = vi.fn(async ({ entries }: { entries: { entryId: string }[] }) =>
    entries.map((entry) => ({ entryId: entry.entryId, url: `url://${entry.entryId}` })),
  );
  const { result, rerender } = renderHook(
    ({ sessionId }) => useThumbnails({ sessionId, drivePort: portWith(requestThumbnailHandles) }),
    { initialProps: { sessionId: "lru-a" } },
  );
  await act(async () => {
    result.current.onVisibleEntriesChange(items);
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(result.current.thumbnailUrls.size).toBe(THUMBNAIL_URL_CACHE_CAPACITY);
  expect(result.current.thumbnailUrls.has("e-0")).toBe(false);
  expect(result.current.thumbnailUrls.has(`e-${THUMBNAIL_URL_CACHE_CAPACITY + 9}`)).toBe(true);

  rerender({ sessionId: "lru-b" });
  expect(result.current.thumbnailUrls.size).toBe(0);
  rerender({ sessionId: "lru-a" });
  expect(result.current.thumbnailUrls.size).toBe(0);
});

it("thc_b11_first_entry_batch_sent_without_debounce", async () => {
  vi.useFakeTimers();
  const requestThumbnailHandles = vi.fn(async ({ entries }: { entries: { entryId: string }[] }) =>
    entries.map((entry) => ({ entryId: entry.entryId, url: `url://${entry.entryId}` })),
  );
  const { result, rerender } = renderHook(
    ({ scope }) => useThumbnails({ sessionId: "debounce", drivePort: portWith(requestThumbnailHandles), scope }),
    { initialProps: { scope: 1 } },
  );
  await act(async () => {
    result.current.onVisibleEntriesChange([image("first")]);
    await Promise.resolve();
  });
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(1);

  requestThumbnailHandles.mockClear();
  rerender({ scope: 2 });
  act(() => result.current.onVisibleEntriesChange([image("second")]));
  // No timer advance: the first visible batch of the newly entered folder is sent now.
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(1);
  expect(requestThumbnailHandles.mock.calls[0]?.[0]).toEqual({
    expectedSessionId: "debounce",
    // THC-S16d: the handles DTO carries the canonical epoch-ms form.
    entries: [{ entryId: "second", modifiedAt: "1796342400000" }],
  });
});

it("thc_b11_cached_image_has_no_fade", () => {
  const completeSpy = vi.spyOn(HTMLImageElement.prototype, "complete", "get").mockReturnValue(true);
  const widthSpy = vi.spyOn(HTMLImageElement.prototype, "naturalWidth", "get").mockReturnValue(64);
  try {
    const { container } = render(
      <FileCard
        entry={image("cached")}
        selected={false}
        metaText="1 KB"
        starredLabel="已星标"
        thumbnailUrl="url://cached"
        onSelect={vi.fn()}
        onOpen={vi.fn()}
        onArrowNav={vi.fn()}
      />,
    );
    const img = container.querySelector("img.mp-file-card-thumb-img") as HTMLImageElement;
    expect(img.classList.contains("is-loaded")).toBe(true);
    expect(img.classList.contains("is-cached")).toBe(true);
  } finally {
    completeSpy.mockRestore();
    widthSpy.mockRestore();
  }
  const { container } = render(
    <FileCard
      entry={image("network")}
      selected={false}
      metaText="1 KB"
      starredLabel="已星标"
      thumbnailUrl="url://network"
      onSelect={vi.fn()}
      onOpen={vi.fn()}
      onArrowNav={vi.fn()}
    />,
  );
  const img = container.querySelector("img.mp-file-card-thumb-img") as HTMLImageElement;
  fireEvent.load(img);
  expect(img.classList.contains("is-loaded")).toBe(true);
  expect(img.classList.contains("is-cached")).toBe(false);
});

it("thc_b11_stale_handle_rerequests_not_broken", async () => {
  vi.useFakeTimers();
  // THC-S18 (a): a stale HANDLE is exactly this rule's subject, so the
  // answers carry our own scheme; a direct CDN url would soft-retry first.
  const urls = ["http://mypikpak-thumb.localhost/stale", "http://mypikpak-thumb.localhost/fresh"];
  const requestThumbnailHandles = vi.fn(async ({ entries }: { entries: { entryId: string }[] }) =>
    entries.map((entry) => ({ entryId: entry.entryId, url: urls.shift() ?? "http://mypikpak-thumb.localhost/unexpected" })),
  );
  const { result } = renderHook(() =>
    useThumbnails({ sessionId: "stale", drivePort: portWith(requestThumbnailHandles) }),
  );
  await act(async () => {
    result.current.onVisibleEntriesChange([image("photo")]);
    await Promise.resolve();
  });
  expect(result.current.thumbnailUrls.get("photo")).toBe("http://mypikpak-thumb.localhost/stale");

  act(() => result.current.onThumbnailError("photo", "http://mypikpak-thumb.localhost/stale"));
  // The broken URL is gone immediately, so the card shows its icon, never a broken image.
  expect(result.current.thumbnailUrls.has("photo")).toBe(false);
  // THC-S14 (PR-3a, amended here; supersedes the immediate per-tile retry of
  // R59-B11): the retried id joins the next THC-B18 throttled send with
  // retry:true instead of issuing its own request.
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(2);
  expect(requestThumbnailHandles.mock.calls[1]?.[0].entries).toEqual([
    { entryId: "photo", modifiedAt: "1796342400000", retry: true },
  ]);
  expect(result.current.thumbnailUrls.get("photo")).toBe("http://mypikpak-thumb.localhost/fresh");

  act(() => result.current.onThumbnailError("photo", "http://mypikpak-thumb.localhost/fresh"));
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(2);
  expect(result.current.thumbnailUrls.has("photo")).toBe(false);
});

it("thc_b11_account_isolation", async () => {
  const requestThumbnailHandles = vi.fn(async ({ expectedSessionId, entries }: { expectedSessionId: string; entries: { entryId: string }[] }) =>
    entries.map((entry) => ({ entryId: entry.entryId, url: `url://${expectedSessionId}/${entry.entryId}` })),
  );
  const { result, rerender } = renderHook(
    ({ sessionId }) => useThumbnails({ sessionId, drivePort: portWith(requestThumbnailHandles) }),
    { initialProps: { sessionId: "account-a" } },
  );
  await act(async () => {
    result.current.onVisibleEntriesChange([image("shared-id")]);
    await Promise.resolve();
  });
  expect(result.current.thumbnailUrls.get("shared-id")).toBe("url://account-a/shared-id");

  rerender({ sessionId: "account-b" });
  expect(result.current.thumbnailUrls.size).toBe(0);
  await act(async () => {
    result.current.onVisibleEntriesChange([image("shared-id")]);
    await Promise.resolve();
  });
  expect(result.current.thumbnailUrls.get("shared-id")).toBe("url://account-b/shared-id");
  expect(result.current.thumbnailUrls.get("shared-id")).not.toContain("account-a");

  rerender({ sessionId: "account-a" });
  expect(result.current.thumbnailUrls.size).toBe(0);
});

it("thc_b11_image_error_calls_owner_drop", () => {
  const onThumbnailError = vi.fn();
  const { container } = render(
    <FileCard
      entry={image("img")}
      selected={false}
      metaText="1 KB"
      starredLabel="已星标"
      thumbnailUrl="url://broken"
      onThumbnailError={onThumbnailError}
      onSelect={vi.fn()}
      onOpen={vi.fn()}
      onArrowNav={vi.fn()}
    />,
  );
  fireEvent.error(container.querySelector("img.mp-file-card-thumb-img") as HTMLImageElement);
  expect(onThumbnailError).toHaveBeenCalledWith("img", "url://broken");
  expect(container.querySelector("img.mp-file-card-thumb-img")).toBeNull();
});

it("thc_b11_retry_resets_across_folder_revisit", async () => {
  vi.useFakeTimers();
  let seq = 0;
  const cancelThumbnails = vi.fn(async () => {});
  const requestThumbnailHandles = vi.fn(async ({ entries }: { entries: { entryId: string }[] }) =>
    entries.map((entry) => ({ entryId: entry.entryId, url: `http://mypikpak-thumb.localhost/${entry.entryId}/${++seq}` })),
  );
  const port = { requestThumbnailHandles, cancelThumbnails };
  const { result, rerender } = renderHook(
    ({ scope }) => useThumbnails({ sessionId: "revisit", drivePort: port, scope }),
    { initialProps: { scope: 1 } },
  );
  await act(async () => {
    result.current.onVisibleEntriesChange([image("photo")]);
    await Promise.resolve();
  });
  expect(result.current.thumbnailUrls.get("photo")).toBe("http://mypikpak-thumb.localhost/photo/1");

  // First failure triggers one retry (and cancels the old handle so Rust issues
  // a fresh one). THC-S14 (PR-3a): the retried id joins the next throttled
  // send with retry:true instead of issuing an immediate standalone request.
  act(() => result.current.onThumbnailError("photo", "http://mypikpak-thumb.localhost/photo/1"));
  expect(cancelThumbnails).toHaveBeenCalledWith({ expectedSessionId: "revisit", entryIds: ["photo"] });
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(requestThumbnailHandles).toHaveBeenCalledTimes(2);
  expect(requestThumbnailHandles.mock.calls[1]?.[0].entries).toEqual([
    { entryId: "photo", modifiedAt: "1796342400000", retry: true },
  ]);
  expect(result.current.thumbnailUrls.get("photo")).toBe("http://mypikpak-thumb.localhost/photo/2");

  // Second failure in the same folder visit does not loop.
  act(() => result.current.onThumbnailError("photo", "http://mypikpak-thumb.localhost/photo/2"));
  expect(result.current.thumbnailUrls.has("photo")).toBe(false);

  // Leaving and re-entering the folder (new scope) resets retry bookkeeping and loads again.
  rerender({ scope: 2 });
  await act(async () => {
    result.current.onVisibleEntriesChange([image("other")]);
    await Promise.resolve();
  });
  rerender({ scope: 3 });
  await act(async () => {
    result.current.onVisibleEntriesChange([image("photo")]);
    await Promise.resolve();
  });
  expect(result.current.thumbnailUrls.get("photo")).toBe("http://mypikpak-thumb.localhost/photo/4");
});