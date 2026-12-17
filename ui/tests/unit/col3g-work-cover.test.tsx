import { act, fireEvent, render, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { WorkPage } from "../../src/features/collections/components/works/WorkPage";
import { zhCN } from "../../src/locales/zh-CN";
import { useWorkCover } from "../../src/features/collections/components/works/useWorkCover";
import { thumbnailUrlCache } from "../../src/components/thumbnailUrlCache";
import type { DriveEntry } from "../../src/domain/drive";
import type { WorkCover, WorkDetail } from "../../src/domain/collectionWorks";

const folder: DriveEntry = { id: "film", name: "示例作品", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
const video: DriveEntry = { id: "video-1", name: "第一集.mp4", kind: "file", category: "video", sizeBytes: 1000, modifiedAt: null, starred: false };
const imageCover: WorkCover = { entryId: "cover.jpg", modifiedAt: "2026-12-01T00:00:00Z", source: "auto" };
const frameCover: WorkCover = { entryId: "video-1", modifiedAt: "2026-12-01T00:00:00Z", source: "videoFrame" };
const detail = (cover: WorkCover): WorkDetail => ({ folderId: "film", coverage: "complete", cover, totalSizeBytes: 1000, videos: [{ entry: video, subtitleEntryIds: [], history: null }], stills: [], subfolders: [], others: [], alsoIn: [] });

describe("COL-3g work-page cover", () => {
  beforeEach(() => {
    thumbnailUrlCache.reset();
  });

  it("col3g_work_cover_keeps_grid_until_original_loaded", () => {
    const view = render(<WorkPage labels={zhCN.shell.works.workPage} folder={folder} detail={detail(imageCover)} thumbnails={new Map([["cover.jpg", "http://mypikpak-thumb.localhost/grid"]])} onPlay={() => {}} onReveal={() => {}} onDownload={() => {}} onAdd={() => {}} onOpenStill={() => {}} onSetCover={() => {}} onRemove={() => {}} onAlsoIn={() => {}} />);
    const hero = view.container.querySelector(".mp-work-cover")!;
    expect(hero.querySelector("img.mp-cover-foreground")?.getAttribute("src")).toBe("http://mypikpak-thumb.localhost/grid");
    expect(hero.querySelector(".mp-work-cover-sharp")).toBeNull();

    view.rerender(<WorkPage labels={zhCN.shell.works.workPage} folder={folder} detail={detail(imageCover)} thumbnails={new Map([["cover.jpg", "http://mypikpak-thumb.localhost/grid"]])} coverUrl="http://mypikpak-media.localhost/original" onPlay={() => {}} onReveal={() => {}} onDownload={() => {}} onAdd={() => {}} onOpenStill={() => {}} onSetCover={() => {}} onRemove={() => {}} onAlsoIn={() => {}} />);
    const sharp = hero.querySelector(".mp-work-cover-sharp")!;
    expect(sharp.className).not.toContain("is-ready");
    // The grid layer keeps painting underneath: no flash to placeholder (COL-3g-3).
    expect(hero.querySelector("img.mp-cover-foreground")?.getAttribute("src")).toContain("/grid");
    const sharpImages = sharp.querySelectorAll("img");
    expect(sharpImages.length).toBeGreaterThan(0);
    act(() => { fireEvent.load(sharp.querySelector("img.mp-cover-foreground")!); });
    expect(hero.querySelector(".mp-work-cover-sharp")!.className).toContain("is-ready");
    expect(hero.querySelectorAll("img.mp-cover-foreground").length).toBe(2);
  });

  it("col3g_video_frame_cover_requests_large", async () => {
    thumbnailUrlCache.useSession("session-1");
    const requestThumbnailHandles = vi.fn().mockResolvedValue([{ entryId: "video-1", url: "http://mypikpak-thumb.localhost/large" }]);
    const workCoverImage = vi.fn();
    const ports = { drivePort: { requestThumbnailHandles }, worksPort: { workCoverImage } };
    const { result } = renderHook(() => useWorkCover("session-1", frameCover, ports));
    await act(async () => {});
    expect(requestThumbnailHandles).toHaveBeenCalledWith({
      expectedSessionId: "session-1",
      entries: [{ entryId: "video-1", modifiedAt: "2026-12-01T00:00:00Z" }],
      size: "large",
    });
    expect(workCoverImage).not.toHaveBeenCalled();
    expect(result.current.url).toBe("http://mypikpak-thumb.localhost/large");
  });

  it("col3g_image_cover_requests_original_once_and_uses_cache_on_reentry", async () => {
    thumbnailUrlCache.useSession("session-1");
    const requestThumbnailHandles = vi.fn();
    const workCoverImage = vi.fn().mockResolvedValue({ url: "http://mypikpak-media.localhost/original" });
    const ports = { drivePort: { requestThumbnailHandles }, worksPort: { workCoverImage } };
    const first = renderHook(() => useWorkCover("session-1", imageCover, ports));
    await act(async () => {});
    expect(workCoverImage).toHaveBeenCalledTimes(1);
    expect(workCoverImage).toHaveBeenCalledWith({ expectedSessionId: "session-1", entryId: "cover.jpg", modifiedAt: "2026-12-01T00:00:00Z" });
    expect(requestThumbnailHandles).not.toHaveBeenCalled();
    expect(first.result.current.url).toBe("http://mypikpak-media.localhost/original");
    first.unmount();
    // Re-opening the work page serves the size-keyed cache without a second request (COL-3g-5).
    const second = renderHook(() => useWorkCover("session-1", imageCover, ports));
    await act(async () => {});
    expect(workCoverImage).toHaveBeenCalledTimes(1);
    expect(second.result.current.url).toBe("http://mypikpak-media.localhost/original");
  });

  it("col3g_failed_original_falls_back_to_large_then_grid", async () => {
    thumbnailUrlCache.useSession("session-1");
    const requestThumbnailHandles = vi.fn().mockResolvedValue([]);
    const workCoverImage = vi.fn().mockRejectedValue(new Error("stale_session"));
    const { result } = renderHook(() => useWorkCover("session-1", imageCover, { drivePort: { requestThumbnailHandles }, worksPort: { workCoverImage } }));
    await act(async () => {});
    expect(requestThumbnailHandles).toHaveBeenCalledWith(expect.objectContaining({ size: "large" }));
    expect(result.current.url).toBeUndefined();
  });

  it("col3g_r1_evicted_cover_url_refetches_once", async () => {
    thumbnailUrlCache.useSession("session-1");
    const workCoverImage = vi.fn()
      .mockResolvedValueOnce({ url: "http://mypikpak-media.localhost/evicted" })
      .mockResolvedValueOnce({ url: "http://mypikpak-media.localhost/fresh" });
    const requestThumbnailHandles = vi.fn().mockResolvedValue([{ entryId: "cover.jpg", url: "http://mypikpak-thumb.localhost/large" }]);
    const { result } = renderHook(() => useWorkCover("session-1", imageCover, { drivePort: { requestThumbnailHandles }, worksPort: { workCoverImage } }));
    await act(async () => {});
    expect(result.current.url).toBe("http://mypikpak-media.localhost/evicted");
    // The <img> load fails (handle evicted): drop the cache entry and refetch once.
    act(() => { result.current.onError(); });
    await act(async () => {});
    expect(workCoverImage).toHaveBeenCalledTimes(2);
    expect(result.current.url).toBe("http://mypikpak-media.localhost/fresh");
    // A second failure of the same rendition steps down to large — never an endless refetch.
    act(() => { result.current.onError(); });
    await act(async () => {});
    expect(workCoverImage).toHaveBeenCalledTimes(2);
    expect(requestThumbnailHandles).toHaveBeenCalledWith(expect.objectContaining({ size: "large" }));
    expect(result.current.url).toBe("http://mypikpak-thumb.localhost/large");
  });
});
