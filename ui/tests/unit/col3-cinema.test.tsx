import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { computeVirtualWindow, GRID_CARD_HEIGHT } from "../../src/components/useVirtualRows";
import type { CollectionWorksPort, WorkSummary } from "../../src/ipc/collectionWorksAdapter";
import { useWorkSummaries } from "../../src/features/collections/hooks/useWorkSummaries";
import { WorkPage } from "../../src/features/collections/components/works/WorkPage";
import { zhCN } from "../../src/locales/zh-CN";
import { PosterCard } from "../../src/features/collections/components/works/PosterCard";
import { CoverImage } from "../../src/features/collections/components/works/CoverImage";
import { useWorkCover } from "../../src/features/collections/components/works/useWorkCover";
import { thumbnailUrlCache } from "../../src/components/thumbnailUrlCache";
import type { DriveEntry } from "../../src/domain/drive";
import type { WorkDetail } from "../../src/domain/collectionWorks";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { CollectionOverview } from "../../src/features/collections/components/CollectionOverview";
import { toCollectionEntry } from "../../src/features/collections/collectionItems";
import { createSyntheticCollections } from "../../preview/scenarios/collections";

const summary = (folderId: string): WorkSummary => ({ folderId, coverage: "complete", isWork: true, videoCount: 1, imageCount: 1, subtitleCount: 0, countsTruncated: false, cover: null, firstVideoId: "video", resume: null });
const folder: DriveEntry = { id: "film", name: "示例作品", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
const video: DriveEntry = { id: "video-1", name: "第一集.mp4", kind: "file", category: "video", sizeBytes: 1000, modifiedAt: null, starred: false };
const still: DriveEntry = { id: "still-1", name: "剧照.jpg", kind: "file", category: "image", sizeBytes: 1000, modifiedAt: null, starred: false };
const detail: WorkDetail = { folderId: "film", coverage: "complete", cover: { entryId: "cover", modifiedAt: null, source: "manual" }, totalSizeBytes: 1000, videos: [{ entry: video, subtitleEntryIds: ["subtitle-1"], history: { positionMs: 300, durationMs: 1000, status: "playing" } }], stills: [still], subfolders: [], others: [{ ...video, id: "other-1", name: "说明.pdf", category: "doc" }], alsoIn: ["actors"] };

describe("COL-3 cinema", () => {
  it("col_4_cover_fit_threshold_and_src_change", () => {
    const placeholder = <span>正在加载封面</span>;
    const view = render(<CoverImage src="/wide.jpg" placeholder={placeholder} />);
    expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "pending");
    expect(view.getByText("正在加载封面")).toBeVisible();
    const wide = view.container.querySelector<HTMLImageElement>(".mp-cover-foreground")!;
    Object.defineProperties(wide, { naturalWidth: { value: 1600, configurable: true }, naturalHeight: { value: 900, configurable: true } });
    fireEvent.load(wide);
    expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "fill");
    expect(view.container.querySelector(".mp-cover-backdrop")).toBeNull();

    view.rerender(<CoverImage src="/panorama.jpg" placeholder={placeholder} />);
    expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "pending");
    expect(view.getByText("正在加载封面")).toBeVisible();
    const panorama = view.container.querySelector<HTMLImageElement>(".mp-cover-foreground")!;
    Object.defineProperties(panorama, { naturalWidth: { value: 2350, configurable: true }, naturalHeight: { value: 1000, configurable: true } });
    fireEvent.load(panorama);
    expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "matted");
    expect(view.container.querySelector(".mp-cover-backdrop")).toHaveAttribute("src", "/panorama.jpg");

    view.rerender(<CoverImage src="/portrait.jpg" placeholder={placeholder} />);
    expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "pending");
    const portrait = view.container.querySelector<HTMLImageElement>(".mp-cover-foreground")!;
    Object.defineProperties(portrait, { naturalWidth: { value: 600, configurable: true }, naturalHeight: { value: 900, configurable: true } });
    fireEvent.load(portrait);
    expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "matted");
    expect(view.container.querySelector(".mp-cover-backdrop")).toHaveAttribute("src", "/portrait.jpg");
  });

  it("col_4_cover_cached_image_resolves_on_mount", () => {
    const prototype = HTMLImageElement.prototype;
    const descriptors = ["complete", "naturalWidth", "naturalHeight"].map((key) => [key, Object.getOwnPropertyDescriptor(prototype, key)] as const);
    Object.defineProperties(prototype, {
      complete: { configurable: true, get(this: HTMLImageElement) { return this.getAttribute("src") === "/cached.jpg"; } },
      naturalWidth: { configurable: true, get(this: HTMLImageElement) { return this.getAttribute("src") === "/cached.jpg" ? 600 : 0; } },
      naturalHeight: { configurable: true, get(this: HTMLImageElement) { return this.getAttribute("src") === "/cached.jpg" ? 900 : 0; } },
    });
    try {
      const view = render(<CoverImage src="/cached.jpg" placeholder={<span>正在加载封面</span>} />);
      expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "matted");
      expect(view.queryByText("正在加载封面")).toBeNull();
      expect(view.container.querySelector(".mp-cover-backdrop")).toHaveAttribute("src", "/cached.jpg");
      view.unmount();
    } finally {
      for (const [key, descriptor] of descriptors) {
        if (descriptor) Object.defineProperty(prototype, key, descriptor);
        else Reflect.deleteProperty(prototype, key);
      }
    }
  });

  it("col_4_cover_matted_backdrop_respects_appearance_css", () => {
    const root = document.documentElement;
    const previous = root.getAttribute("data-reduced-transparency");
    root.setAttribute("data-reduced-transparency", "true");
    try {
      const view = render(<CoverImage src="/portrait.jpg" />);
      const portrait = view.container.querySelector<HTMLImageElement>(".mp-cover-foreground")!;
      Object.defineProperties(portrait, { naturalWidth: { value: 600, configurable: true }, naturalHeight: { value: 900, configurable: true } });
      fireEvent.load(portrait);
      expect(view.container.querySelector(".mp-cover-image")).toHaveAttribute("data-cover-fit", "matted");
      expect(view.container.querySelector(".mp-cover-backdrop")).toHaveAttribute("src", "/portrait.jpg");
      expect(root).toHaveAttribute("data-reduced-transparency", "true");
    } finally {
      if (previous === null) root.removeAttribute("data-reduced-transparency");
      else root.setAttribute("data-reduced-transparency", previous);
    }
  });

  it("col_3g_cover_error_hides_broken_image_and_keeps_placeholder", () => {
    const onError = vi.fn();
    const view = render(<CoverImage src="/dead.jpg" placeholder={<span>正在加载封面</span>} onError={onError} />);
    const img = view.container.querySelector<HTMLImageElement>(".mp-cover-foreground")!;
    fireEvent.error(img);
    expect(onError).toHaveBeenCalledTimes(1);
    expect(view.container.querySelector(".mp-cover-foreground")).toBeNull();
    expect(view.queryByText("正在加载封面")).not.toBeNull();
    view.rerender(<CoverImage src="/fresh.jpg" placeholder={<span>正在加载封面</span>} onError={onError} />);
    expect(view.container.querySelector(".mp-cover-foreground")).toHaveAttribute("src", "/fresh.jpg");
  });

  it("col_3g_cover_steps_down_original_large_grid", async () => {
    thumbnailUrlCache.useSession("cover-step");
    const requestThumbnailHandles = vi.fn(async (input: { size?: string }) =>
      input.size === "large" ? [] : [{ entryId: "cover", url: "grid-url" }]);
    const { result } = renderHook(() => useWorkCover("cover-step", { entryId: "cover", modifiedAt: null, source: "manual" }, {
      drivePort: { requestThumbnailHandles },
      worksPort: { workCoverImage: vi.fn(async () => { throw new Error("original unreadable"); }) },
    }));
    await waitFor(() => expect(result.current.url).toBe("grid-url"));
    expect(requestThumbnailHandles.mock.calls.some(([input]) => input.size === "large")).toBe(true);
    thumbnailUrlCache.reset();
  });

  it("col_3e_overview_renders_root_cards_with_posters", () => {
    const root = { collectionId: "library", parentId: null, name: "电影", itemCount: 3, directItemCount: 1, createdAtMs: 1, updatedAtMs: 1 };
    const child = { ...root, collectionId: "child", parentId: root.collectionId, name: "系列" };
    const posters = ["one", "two", "three"].map((id) => toCollectionEntry({ ...still, id }));
    const thumbnails = new Map(posters.map(({ id }) => [id, `https://preview.invalid/${id}.jpg`]));
    const onOpen = vi.fn();
    render(<CollectionOverview roots={[root]} allNodes={[root, child]} shelves={new Map([[root.collectionId, { count: 3, posters }]])} thumbnails={thumbnails} onOpen={onOpen} />);
    const card = screen.getByRole("button", { name: /电影.*1 个子合集.*3 部作品/ });
    expect(card).toBeVisible();
    expect([...card.querySelectorAll(".mp-cinema-fan .mp-cover-foreground")].map((image) => image.getAttribute("src"))).toEqual([...thumbnails.values()]);
    expect(screen.getAllByRole("button")).toEqual([card]);
    fireEvent.doubleClick(card);
    expect(onOpen).toHaveBeenCalledWith("library");
  });

  it("col_3_first_paint_does_not_wait_for_summaries", async () => {
    const sessionId = "first-paint";
    const { port } = createSyntheticCollections(() => "account", (_account, id) => id === folder.id ? folder : null);
    const collection = await port.create({ expectedSessionId: sessionId, name: "首屏影库" });
    await port.setMemberships({ expectedSessionId: sessionId, entryIds: [folder.id], addCollectionIds: [collection.collectionId], removeCollectionIds: [] });
    const resolvers: ((value: WorkSummary[]) => void)[] = [];
    const workSummaries = vi.fn(() => new Promise<WorkSummary[]>((resolve) => resolvers.push(resolve)));
    const worksPort = { workSummaries } as unknown as CollectionWorksPort;
    render(<CollectionsPage port={port} sessionId={sessionId} drivePort={{}} worksPort={worksPort} onPublishFeedback={() => {}} />);
    const tree = await screen.findByRole("tree", { name: "合集树" });
    fireEvent.click(within(tree).getByRole("button", { name: "首屏影库" }));
    expect(await screen.findByRole("option", { name: /示例作品/ })).toBeVisible();
    await waitFor(() => expect(workSummaries).toHaveBeenCalledWith({ expectedSessionId: sessionId, folderIds: [folder.id] }), { timeout: 2000 });
    expect(screen.queryByText("1 个视频")).toBeNull();
    await act(async () => { for (const resolve of resolvers) resolve([summary(folder.id)]); });
    expect(screen.getByText("1 个视频")).toBeVisible();
  });
  it("useVirtualRows default-unchanged test", () => {
    expect(GRID_CARD_HEIGHT).toBe(192);
    expect(computeVirtualWindow(20, "grid", null, null, null).rowHeight).toBe(192);
    expect(computeVirtualWindow(20, "list", null, null, null).rowHeight).toBe(56);
  });

  it("col_3e_wall_virtualized_over_1000", () => {
    const window = computeVirtualWindow(1200, "grid", null, null, null);
    const visible = (window.endRow - window.startRow + 1) * window.columns;
    expect(visible).toBeLessThan(1200);
    expect(window.startRow).toBe(0);
  });

  it("col_3b_stale_summary_dropped", async () => {
    let firstResolve!: (value: WorkSummary[]) => void;
    const workSummaries = vi.fn().mockImplementationOnce(() => new Promise<WorkSummary[]>((resolve) => { firstResolve = resolve; })).mockResolvedValueOnce([summary("b")]);
    const port = { workSummaries } as unknown as CollectionWorksPort;
    const entries = [{ id: "a", kind: "folder" }, { id: "b", kind: "folder" }];
    const { result } = renderHook(() => useWorkSummaries(port, "session", entries));
    act(() => result.current.onVisible(0, 0));
    act(() => result.current.onVisible(1, 1));
    await act(async () => { firstResolve([summary("a")]); await Promise.resolve(); });
    expect(result.current.summaries.a).toBeUndefined();
    expect(result.current.summaries.b).toEqual(summary("b"));

    let resolveOldSession!: (value: WorkSummary[]) => void;
    workSummaries.mockImplementationOnce(() => new Promise<WorkSummary[]>((resolve) => { resolveOldSession = resolve; }))
      .mockResolvedValueOnce([{ ...summary("a"), videoCount: 9 }]);
    const sessions = renderHook(({ session }) => useWorkSummaries(port, session, entries), { initialProps: { session: "old" } });
    act(() => sessions.result.current.onVisible(0, 0));
    sessions.rerender({ session: "new" });
    act(() => sessions.result.current.onVisible(0, 0));
    await act(async () => { resolveOldSession([summary("a")]); await Promise.resolve(); });
    expect(sessions.result.current.summaries.a?.videoCount).toBe(9);
  });

  it("col_3b_drive_change_refreshes_only_affected", async () => {
    const workSummaries = vi.fn().mockResolvedValue([summary("a"), summary("b")]);
    const port = { workSummaries } as unknown as CollectionWorksPort;
    const entries = [{ id: "a", kind: "folder" }, { id: "b", kind: "folder" }];
    const { result } = renderHook(() => useWorkSummaries(port, "session", entries));
    act(() => result.current.onVisible(0, 1));
    await act(async () => { await Promise.resolve(); });
    act(() => result.current.refreshAffected(["b"]));
    expect(workSummaries.mock.calls.map(([input]) => input.folderIds)).toEqual([["a", "b"], ["b"]]);
  });

  it("col_3b_drive_change_evicts_offscreen_summary (C3UI-F20)", async () => {
    const workSummaries = vi.fn().mockImplementation(async ({ folderIds }: { folderIds: string[] }) => folderIds.map(summary));
    const port = { workSummaries } as unknown as CollectionWorksPort;
    const entries = [{ id: "a", kind: "folder" }, { id: "b", kind: "folder" }];
    const { result } = renderHook(() => useWorkSummaries(port, "session", entries));
    act(() => result.current.onVisible(0, 1));
    await act(async () => { await Promise.resolve(); });
    act(() => result.current.onVisible(0, 0));
    act(() => result.current.refreshAffected(["b"]));
    act(() => result.current.onVisible(0, 1));
    expect(workSummaries.mock.calls.map(([input]) => input.folderIds)).toEqual([["a", "b"], ["b"]]);
  });

  it("col_3c_work_page_sections", () => {
    render(<WorkPage labels={zhCN.shell.works.workPage} folder={folder} detail={detail} summary={{ ...summary("film"), subtitleCount: 1, resume: { entryId: video.id, positionMs: 300, durationMs: 1000, updatedAtMs: 1_766_000_000_000 } }} thumbnails={new Map()} onPlay={() => {}} onReveal={() => {}} onDownload={() => {}} onAdd={() => {}} onOpenStill={() => {}} onSetCover={() => {}} onRemove={() => {}} onAlsoIn={() => {}} />);
    expect(screen.getByRole("heading", { name: "示例作品" })).toBeVisible();
    expect(screen.getByRole("heading", { name: /^视频/ })).toBeVisible();
    expect(screen.getByRole("heading", { name: /^剧照/ })).toBeVisible();
    expect(screen.getByText("字幕")).toBeVisible();
  });

  it("col_3c_also_in_navigates", () => {
    const navigate = vi.fn();
    render(<WorkPage labels={zhCN.shell.works.workPage} folder={folder} detail={detail} summary={summary("film")} thumbnails={new Map()} collectionNames={new Map([["actors", "演员"]])} onPlay={() => {}} onReveal={() => {}} onDownload={() => {}} onAdd={() => {}} onOpenStill={() => {}} onSetCover={() => {}} onRemove={() => {}} onAlsoIn={navigate} />);
    fireEvent.click(screen.getByRole("button", { name: "演员" }));
    expect(navigate).toHaveBeenCalledWith("actors");
    fireEvent.click(screen.getByRole("button", { name: "更多" }));
    expect(screen.getByRole("menuitem", { name: "设为封面" })).toBeVisible();
  });

  it("col_3c_stills_exclude_cover_and_set_cover", () => {
    const setCover = vi.fn();
    render(<WorkPage labels={zhCN.shell.works.workPage} folder={folder} detail={{ ...detail, stills: [{ ...still, id: "cover", name: "封面.jpg" }, still] }} thumbnails={new Map()} onPlay={() => {}} onReveal={() => {}} onDownload={() => {}} onAdd={() => {}} onOpenStill={() => {}} onSetCover={setCover} onRemove={() => {}} onAlsoIn={() => {}} />);
    expect(screen.queryByRole("option", { name: "剧照 封面.jpg" })).toBeNull();
    // CONS-R14: a still is a selectable option; the menu still sets the cover.
    fireEvent.contextMenu(screen.getByRole("option", { name: "剧照 剧照.jpg" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "设为封面" }));
    expect(setCover).toHaveBeenCalledWith("still-1");
  });

  it("col_3a_reveal_still_navigates_files", () => {
    const reveal = vi.fn();
    render(<WorkPage labels={zhCN.shell.works.workPage} folder={folder} detail={detail} thumbnails={new Map()} onPlay={() => {}} onReveal={() => {}} onRevealEntry={reveal} onDownload={() => {}} onAdd={() => {}} onOpenStill={() => {}} onSetCover={() => {}} onRemove={() => {}} onAlsoIn={() => {}} />);
    fireEvent.contextMenu(screen.getByRole("option", { name: "剧照 剧照.jpg" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "打开所在文件夹" }));
    expect(reveal).toHaveBeenCalledWith(still);
  });

  it("col_3c_others_collapsed", () => {
    render(<WorkPage labels={zhCN.shell.works.workPage} folder={folder} detail={detail} thumbnails={new Map()} onPlay={() => {}} onReveal={() => {}} onDownload={() => {}} onAdd={() => {}} onOpenStill={() => {}} onSetCover={() => {}} onRemove={() => {}} onAlsoIn={() => {}} />);
    expect(screen.queryByText("说明.pdf")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "其他 1 个文件" }));
    expect(screen.getByText("说明.pdf")).toBeVisible();
  });

  it("col_3e_quick_play_opens_first_or_resume", () => {
    const play = vi.fn();
    render(<PosterCard labels={zhCN.shell.works.poster} entry={folder} summary={{ ...summary("film"), firstVideoId: video.id }} selected={false} onOpen={() => {}} onPlay={play} onSelect={() => {}} onContext={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "播放示例作品" }));
    expect(play).toHaveBeenCalledOnce();
  });

  it("col_3f_loose_video_card_plays", () => {
    const play = vi.fn();
    render(<PosterCard labels={zhCN.shell.works.poster} entry={video} selected={false} onOpen={() => {}} onPlay={play} onSelect={() => {}} onContext={() => {}} />);
    fireEvent.doubleClick(screen.getByRole("button", { name: "打开第一集.mp4" }));
    expect(play).toHaveBeenCalledOnce();
  });
});
