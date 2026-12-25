import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, onTestFinished, vi } from "vitest";
import {
  SearchResultsPage,
  createSearchState,
  beginSearch,
  beginLoadMore,
  settleSearch,
  highlightSegments,
  parseSearchResult,
  type SearchPort,
  type SearchCoverage,
} from "../../src/features/search";
import {
  SEARCH_DISPLAY_KEY,
  type DriveEntryDetail,
  type DrivePort,
  type FolderDisplayMode,
} from "../../src/features/files";
import { useDriveDisplayModes } from "../../src/app/hooks/useDriveDisplayModes";
import { hit, port } from "./search-helpers";
import * as searchReducer from "../../src/features/search/state/reducer";
import { FileList } from "../../src/components/FileList";
import { toCollectionEntry } from "../../src/features/files/format";

function renderPage(searchPort: SearchPort, query = { keyword: "海边", filter: null, token: 1 }) {
  return render(
    <SearchResultsPage
      sessionId="s1"
      active
      port={searchPort}
      drivePort={{ listDirectory: vi.fn() }}
      query={query}
      indexStatus={{
        phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
        scannedDirectories: 3, indexedEntries: 9, supportedFilters: ["starred", "image"], lastError: null,
      }}
      onRebuild={vi.fn()}
      onCancelRebuild={vi.fn()}
      onFilterChange={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
}

describe("search reducer (M7-D01/D03)", () => {
  it("drops malformed runtime payloads to an invalid-response error", () => {
    expect(parseSearchResult({ items: "nope" })).toBeNull();
    expect(parseSearchResult({ items: [], nextCursor: "", coverage: { source: "local", completeness: "complete" } })).toBeNull();
    expect(parseSearchResult({ items: [], coverage: { source: "local", completeness: "complete", reason: null } })).toBeNull();
    expect(parseSearchResult({ items: [hit("a", "海边", { matchedRanges: [{ start: -1, end: 0 }] })], nextCursor: null, coverage: { source: "local", completeness: "complete", reason: null } })).toBeNull();
  });

  it("new query epoch fences stale pages, selection and cursors", () => {
    let state = createSearchState("s1");
    state = beginSearch(state, { keyword: "海边", filter: null });
    const oldRequest = state.request!;
    const stale = { ok: true as const, data: { items: [hit("old", "旧结果")], nextCursor: null, coverage: { source: "local", completeness: "complete", reason: null } } };
    expect(settleSearch(state, oldRequest, stale).state.items).toHaveLength(1);
    state = beginSearch(state, { keyword: "夜空", filter: null });
    const late = settleSearch(state, oldRequest, stale);
    expect(late.state).toBe(state); // no mutation from a stale settle
    expect(state.keyword).toBe("夜空");
    expect(state.items).toHaveLength(0);
    expect(state.selectedIds).toHaveLength(0);
  });

  it("duplicate cursors stop appends instead of looping", () => {
    const page = (nextCursor: string | null) => ({
      ok: true as const,
      data: {
        items: [hit("a", "A")], nextCursor,
        coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
      },
    });
    let state = createSearchState("s1");
    state = beginSearch(state, { keyword: "k", filter: null });
    state = settleSearch(state, state.request!, page("c1")).state;
    expect(state.paginationStatus).toBe("has_more");
    const loading = beginLoadMore(state);
    state = settleSearch(loading, loading.request!, page("c1")).state;
    expect(state.paginationStatus).toBe("stopped_duplicate_cursor");
    expect(state.nextCursor).toBeNull();
  });

  it("highlightSegments keeps the original text and marks only hits", () => {
    expect(highlightSegments("Coastal-ROUTES.pdf", [{ start: 0, end: 7 }])).toEqual([
      { text: "Coastal", matched: true },
      { text: "-ROUTES.pdf", matched: false },
    ]);
    expect(highlightSegments("海边日记.mp4", []).map((segment) => segment.text).join("")).toBe("海边日记.mp4");
  });
});

describe("search results page (M7-AC-06)", () => {
  it("SRC-B05b reactivation restores scroll before virtual-window sync without row-0 thrash", async () => {
    const hits = Array.from({ length: 300 }, (_, i) => hit(`id${i}`, `item${i}`));
    const searchPort = port({ query: vi.fn(async () => ({ items: hits, nextCursor: null,
      coverage: { source: "local", completeness: "complete", reason: null } })) as SearchPort["query"] });
    const requestThumbnailHandles = vi.fn(() => new Promise<never>(() => {}));
    const cancelThumbnails = vi.fn(async () => {});
    const drivePort = { listDirectory: vi.fn(), requestThumbnailHandles, cancelThumbnails };
    const page = (active: boolean) => <div className="mp-content-scroll"><SearchResultsPage
      sessionId="s1" active={active} port={searchPort} drivePort={drivePort}
      query={{ keyword: "item", filter: null, token: 1 }} indexStatus={null} viewMode="list"
      onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()}
      onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} /></div>;
    const view = render(page(true));
    await screen.findByText("item0");
    await waitFor(() => expect(requestThumbnailHandles).toHaveBeenCalled(), { timeout: 5_000 });
    requestThumbnailHandles.mockClear();
    const scroll = view.container.querySelector<HTMLElement>(".mp-content-scroll")!;
    Object.defineProperty(scroll, "clientHeight", { value: 400, configurable: true });
    Object.defineProperty(scroll, "scrollHeight", { value: 20000, configurable: true });
    scroll.scrollTop = 2400;
    fireEvent.scroll(scroll);
    expect(view.container.querySelector('[data-entry-id="id0"]')).toBeNull();
    await waitFor(() => expect(requestThumbnailHandles).toHaveBeenCalled(), { timeout: 5_000 });
    const before = Array.from(view.container.querySelectorAll("[data-entry-id]"), (node) => node.getAttribute("data-entry-id"));
    expect(before.some((id) => Number(id?.slice(2)) >= 50)).toBe(true);
    view.rerender(page(false));
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    requestThumbnailHandles.mockClear();
    cancelThumbnails.mockClear();
    const observer = new MutationObserver(() => {});
    observer.observe(scroll, { childList: true, subtree: true });
    view.rerender(page(true));
    const records = observer.takeRecords();
    observer.disconnect();
    expect(scroll.scrollTop).toBe(2400);
    expect(records.flatMap((record) => Array.from(record.addedNodes)).some((node) =>
      node instanceof Element && (node.matches('[data-entry-id="id0"]') || !!node.querySelector('[data-entry-id="id0"]')))).toBe(false);
    expect(Array.from(view.container.querySelectorAll("[data-entry-id]"), (node) => node.getAttribute("data-entry-id"))).toEqual(before);
    expect(cancelThumbnails).not.toHaveBeenCalled();
    expect(requestThumbnailHandles).not.toHaveBeenCalled();
  });

  it("SRC-B05b hidden FilesPage virtual window stays frozen while scrolling search", () => {
    const onVisibleEntriesChange = vi.fn();
    const items = Array.from({ length: 200 }, (_, i) => toCollectionEntry(hit(`id${i}`, `item${i}`), new Date()));
    const view = render(<div className="mp-content-scroll"><FileList active={false} items={items}
      selectedIds={[]} viewMode="list" labels={{ collectionAriaLabel: "files", colName: "name", colSize: "size",
        colModified: "modified", folderKindLabel: "folder", starredLabel: "starred" }}
      onSelect={vi.fn()} onOpen={vi.fn()} onVisibleEntriesChange={onVisibleEntriesChange} /></div>);
    const scroll = view.container.querySelector<HTMLElement>(".mp-content-scroll")!;
    const ids = () => Array.from(view.container.querySelectorAll("[data-entry-id]"), (node) => node.getAttribute("data-entry-id"));
    const before = ids();
    scroll.scrollTop = 2400;
    fireEvent.scroll(scroll);
    fireEvent.resize(window);
    expect(ids()).toEqual(before);
    expect(onVisibleEntriesChange).not.toHaveBeenCalled();
  });

  it("SRC-B05a hidden search virtual window stays frozen across folder scroll", async () => {
    const hits = Array.from({ length: 1000 }, (_, i) => hit(`id${i}`, `item${i}`));
    const searchPort = port({ query: vi.fn(async () => ({ items: hits, nextCursor: null,
      coverage: { source: "local", completeness: "complete", reason: null } })) as SearchPort["query"] });
    const page = (active: boolean) => <div className="mp-content-scroll"><SearchResultsPage
      sessionId="s1" active={active} port={searchPort} drivePort={{ listDirectory: vi.fn() }}
      query={{ keyword: "item", filter: null, token: 1 }} indexStatus={null}
      onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()}
      onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} /></div>;
    const view = render(page(true));
    await screen.findByText("item0");
    const scroll = view.container.querySelector<HTMLElement>(".mp-content-scroll")!;
    scroll.scrollTop = 3000;
    fireEvent.scroll(scroll);
    const grid = view.container.querySelector<HTMLElement>(".mp-file-grid")!;
    const before = grid.style.cssText;
    const ids = () => Array.from(grid.querySelectorAll("[data-entry-id]"), (el) => el.getAttribute("data-entry-id"));
    const beforeIds = ids();
    view.rerender(page(false));
    scroll.scrollTop = 10000;
    fireEvent.scroll(scroll);
    fireEvent.resize(window);
    expect(grid.style.cssText).toBe(before);
    expect(ids()).toEqual(beforeIds);
  });

  it("SRC-B05a returning to large search results skips full-list remapping and restores scroll synchronously", async () => {
    const spy = vi.spyOn(searchReducer, "highlightSegments");
    const now = vi.fn(() => new Date("2026-01-01"));
    const hits = Array.from({ length: 1000 }, (_, i) => hit(`id${i}`, `item${i}`));
    const searchPort = port({ query: vi.fn(async () => ({ items: hits, nextCursor: null,
      coverage: { source: "local", completeness: "complete", reason: null } })) as SearchPort["query"] });
    const page = (active: boolean) => <div className="mp-content-scroll"><SearchResultsPage
      sessionId="s1" active={active} now={now} port={searchPort} drivePort={{ listDirectory: vi.fn() }}
      query={{ keyword: "item", filter: null, token: 1 }} indexStatus={null}
      onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()}
      onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} /></div>;
    const view = render(page(true));
    await screen.findByText("item0");
    const calls = spy.mock.calls.length;
    expect(calls).toBe(1000);
    const scroll = view.container.querySelector<HTMLElement>(".mp-content-scroll")!;
    scroll.scrollTop = 420;
    fireEvent.scroll(scroll);
    view.rerender(page(false));
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    view.rerender(page(true));
    expect(scroll.scrollTop).toBe(420);
    expect(spy).toHaveBeenCalledTimes(calls);
    spy.mockRestore();
  });
  it("R18 search scroll restored on back", async () => {
    const searchPort = port({ query: vi.fn(async () => ({
      items: [hit("a", "海边图片")], nextCursor: null,
      coverage: { source: "local", completeness: "complete", reason: null },
    })) as SearchPort["query"] });
    const page = (active: boolean) => <div className="mp-content-scroll"><SearchResultsPage
      sessionId="s1" active={active} port={searchPort} drivePort={{ listDirectory: vi.fn() }}
      query={{ keyword: "海边", filter: null, token: 1 }} indexStatus={null}
      onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()}
      onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} /> </div>;
    const view = render(page(true));
    await screen.findByText("海边图片");
    const scroll = view.container.querySelector<HTMLElement>(".mp-content-scroll")!;
    await new Promise((resolve) => setTimeout(resolve, 200));
    scroll.scrollTop = 420;
    fireEvent.scroll(scroll);
    view.rerender(page(false));
    scroll.scrollTop = 0;
    fireEvent.scroll(scroll);
    view.rerender(page(true));
    await waitFor(() => expect(scroll.scrollTop).toBe(420));
  });
  it("renders hits with <mark> highlighting, header meta and location labels", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [hit("v1", "海边日记.mp4", { matchedRanges: [{ start: 0, end: 2 }] })],
        nextCursor: null,
        coverage: { source: "local", completeness: "partial", reason: "limit" } as SearchCoverage,
      })) as SearchPort["query"],
    });
    renderPage(searchPort);
    await screen.findByText("日记.mp4");
    const mark = document.querySelector("mark.mp-search-mark");
    expect(mark?.textContent).toBe("海边");
    expect(document.querySelector(".mp-page-meta")).toBeNull();
    expect(screen.queryByText("本地索引 · 部分结果")).toBeNull();
    expect(screen.getByText(/全部文件 \/ 旅行照片/)).toBeInTheDocument();
  });

  it("UI-R58-B6a: a complete local query renders no empty results-meta slot between header and chips", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [hit("v1", "海边日记.mp4")],
        nextCursor: null,
        coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });
    renderPage(searchPort);
    await screen.findByText("海边日记.mp4");
    expect(document.querySelector(".mp-search-results-meta")).toBeNull();
    expect(document.querySelector(".mp-page-meta")).toBeNull();
    expect(document.querySelector(".mp-filter-chip")).not.toBeNull();
  });

  it("fb_1a_no_item_count_under_titles for zero results", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [], nextCursor: null,
        coverage: { source: "local" as const, completeness: "partial" as const, reason: "limit" as const },
      })) as SearchPort["query"],
    });
    renderPage(searchPort, { keyword: "不存在", filter: null, token: 7 });
    await screen.findByText("没有匹配结果");
    expect(document.querySelector(".mp-page-meta")).toBeNull();
    expect(screen.queryByText("本地索引 · 部分结果")).toBeNull();
  });

  it("R63-2: a running search uses shared loading copy and hides its header meta", async () => {
    let release: (result: unknown) => void = () => {};
    const searchPort = port({
      query: vi.fn(() => new Promise((resolve) => { release = resolve; })) as unknown as SearchPort["query"],
    });
    renderPage(searchPort);
    await screen.findByRole("status", { name: "正在加载…" });
    expect(document.querySelector(".mp-page-canvas .mp-loading-state")).not.toBeNull();
    expect(screen.queryByText("正在读取目录")).toBeNull();
    expect(document.querySelector(".mp-page-meta")).toBeNull();
    release({ items: [hit("v1", "海边日记.mp4")], nextCursor: null, coverage: { source: "local", completeness: "complete", reason: null } });
    await screen.findByText("海边日记.mp4");
    expect(document.querySelector(".mp-page-meta")).toBeNull();
  });

  it("shows the empty state with 建立索引 only when nothing is queryable and idle", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [], nextCursor: null, coverage: { source: "none", completeness: "none", reason: null },
      })) as SearchPort["query"],
    });
    const onRebuild = vi.fn();
    render(
      <SearchResultsPage sessionId="s1" active port={searchPort} drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "海边", filter: null, token: 1 }}
        indexStatus={{
          phase: "not_built", generation: null, coverage: { source: "none", completeness: "none", reason: null },
          scannedDirectories: 0, indexedEntries: 0, supportedFilters: [], lastError: null,
        }}
        onRebuild={onRebuild} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()} onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("本地索引尚未建立");
    fireEvent.click(screen.getByRole("button", { name: "建立索引" }));
    expect(onRebuild).toHaveBeenCalledTimes(1);
  });

  it("shows non-blocking building banner with results visible and no blocking empty state", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [hit("v1", "海边日记.mp4")],
        nextCursor: null,
        coverage: { source: "local", completeness: "partial", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });
    const onCancel = vi.fn();
    render(
      <SearchResultsPage sessionId="s1" active port={searchPort} drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "海边", filter: null, token: 1 }}
        indexStatus={{
          phase: "building", generation: 1, coverage: { source: "none", completeness: "none", reason: null },
          scannedDirectories: 2, indexedEntries: 42, supportedFilters: [], lastError: null,
        }}
        onRebuild={vi.fn()} onCancelRebuild={onCancel} onFilterChange={vi.fn()} onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText(/索引建立中，已索引 42 项，结果可能不完整/);
    expect(screen.getByText("海边日记.mp4")).toBeInTheDocument();
    expect(screen.queryByText("本地索引尚未建立")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "取消构建" }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("shows failed banner with reason and retry button", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [], nextCursor: null, coverage: { source: "none", completeness: "none", reason: null },
      })) as SearchPort["query"],
    });
    const onRebuild = vi.fn();
    render(
      <SearchResultsPage sessionId="s1" active port={searchPort} drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "海边", filter: null, token: 1 }}
        indexStatus={{
          phase: "failed", generation: 1, coverage: { source: "none", completeness: "none", reason: null },
          scannedDirectories: 1, indexedEntries: 0, supportedFilters: [], lastError: "network_failed",
        }}
        onRebuild={onRebuild} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()} onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("索引建立失败：网络错误");
    // UI-46: an empty row under the filters would push this state below the others of the page.
    expect(document.querySelector(".mp-search-results-meta")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(onRebuild).toHaveBeenCalledTimes(1);
  });

  it("server errors keep explicit retry and never fall back silently", async () => {
    const searchPort = port({
      query: vi.fn(async () => {
        throw { code: "network_failed", messageKey: "search.remote_failed", retry: "manual" };
      }) as SearchPort["query"],
    });
    renderPage(searchPort);
    await screen.findByText("搜索失败");
    // CONS-R8/CONS-R10 supersede the old 「重试加载」 wording: the retry verb is 重试.
    expect(screen.getByRole("button", { name: "重试" })).toBeInTheDocument();
  });

  it("chip toggling re-queries with the exclusive filter (epoch reset)", async () => {
    const onFilterChange = vi.fn();
    const searchPort = port({
      query: vi.fn(async ({ filter }) => ({
        items: filter === "image" ? [hit("i1", "海岸日出.jpg")] : [hit("v1", "海边日记.mp4")],
        nextCursor: null, coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });
    render(
      <SearchResultsPage sessionId="s1" active port={searchPort} drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "海", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: ["starred", "image"], lastError: null,
        }}
        onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={onFilterChange} onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("海边日记.mp4");
    fireEvent.click(screen.getByRole("button", { name: "图片" }));
    // The page itself defers to the shell: filter changes arrive as a new query token.
    expect(onFilterChange).toHaveBeenCalledWith("image");
  });

  it("opening a folder result routes to the directory view", async () => {
    const onOpenFolder = vi.fn();
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [hit("f1", "相册文件夹", { kind: "folder", category: "folder", sizeBytes: null })],
        nextCursor: null, coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });
    render(
      <SearchResultsPage sessionId="s1" active port={searchPort} drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "相册", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()} onOpenFolder={onOpenFolder}
        onSessionChanged={vi.fn()} />,
    );
    const card = await screen.findByText("相册文件夹");
    fireEvent.doubleClick(card);
    await waitFor(() => expect(onOpenFolder).toHaveBeenCalledWith(expect.objectContaining({ id: "f1" })));
  });

  it("opens image, video, and audio via onOpenMedia while routing folders and documents unchanged", async () => {
    const originalWidth = window.innerWidth;
    window.innerWidth = 1440;
    onTestFinished(() => { window.innerWidth = originalWidth; });
    const user = userEvent.setup();
    const onOpenMedia = vi.fn();
    const onOpenFolder = vi.fn();
    const getEntry = vi.fn(async ({ entryId }: { entryId: string }) => ({
      id: entryId,
      name: entryId === "d1" ? "拍摄清单.pdf" : "海边日记.mp4",
      kind: "file" as const,
      category: entryId === "d1" ? ("doc" as const) : ("video" as const),
      sizeBytes: 100,
      modifiedAt: "2026-11-22T10:00:00.000Z",
      createdAt: null,
      starred: false,
      locationPath: [{ id: null, name: "全部文件" }],
      folderStats: null,
    }));
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [
          hit("v1", "海边日记.mp4", { category: "video" }),
          hit("a1", "海浪环境声.mp3", { category: "audio" }),
          hit("i1", "海岸日出.jpg", { category: "image" }),
          hit("d1", "拍摄清单.pdf", { category: "doc" }),
          hit("f1", "相册文件夹", { kind: "folder", category: "folder", sizeBytes: null, locationLabel: "全部文件" }),
        ],
        nextCursor: null,
        coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });

    render(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn(), getEntry }}
        query={{ keyword: "海", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={onOpenFolder}
        onOpenMedia={onOpenMedia}
        onSessionChanged={vi.fn()}
      />,
    );

    const video = await screen.findByRole("option", { name: /海边日记\.mp4/ });
    await user.dblClick(video);
    expect(onOpenMedia).toHaveBeenNthCalledWith(1, { id: "v1", name: "海边日记.mp4", category: "video" });

    const audio = screen.getByRole("option", { name: /海浪环境声\.mp3/ });
    audio.focus();
    await user.keyboard("{Enter}");
    expect(onOpenMedia).toHaveBeenNthCalledWith(2, { id: "a1", name: "海浪环境声.mp3", category: "audio" });

    const image = screen.getByRole("option", { name: /海岸日出\.jpg/ });
    await user.dblClick(image);
    expect(onOpenMedia).toHaveBeenNthCalledWith(3, { id: "i1", name: "海岸日出.jpg", category: "image" });

    const folder = screen.getByRole("option", { name: /相册文件夹/ });
    await user.dblClick(folder);
    expect(onOpenFolder).toHaveBeenCalledWith(expect.objectContaining({ id: "f1" }));
    expect(onOpenMedia).toHaveBeenCalledTimes(3);

    const doc = screen.getByRole("option", { name: /拍摄清单\.pdf/ });
    await user.dblClick(doc);
    // LC-41 / VWR-B05: a document also reaches the viewer (its unsupported card).
    expect(onOpenMedia).toHaveBeenNthCalledWith(4, { id: "d1", name: "拍摄清单.pdf", category: "doc" });
    expect(onOpenMedia).toHaveBeenCalledTimes(4);

    // Media details remain reachable through the existing selection details action.
    await user.click(video);
    const detailsBtn = await screen.findByRole("button", { name: "详细信息" });
    await user.click(detailsBtn);
    await waitFor(() => expect(getEntry).toHaveBeenCalledWith({ entryId: "v1", expectedSessionId: "s1" }));
    expect(onOpenMedia).toHaveBeenCalledTimes(4);
  });

  it("keeps opening details on double click when onOpenMedia is absent", async () => {
    const user = userEvent.setup();
    const getEntry = vi.fn(async () => ({
      id: "v1",
      name: "海边日记.mp4",
      kind: "file" as const,
      category: "video" as const,
      sizeBytes: 100,
      modifiedAt: "2026-11-22T10:00:00.000Z",
      createdAt: null,
      starred: false,
      locationPath: [{ id: null, name: "全部文件" }],
      folderStats: null,
    }));
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [hit("v1", "海边日记.mp4", { category: "video" })],
        nextCursor: null,
        coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });

    render(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn(), getEntry }}
        query={{ keyword: "海边", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    const video = await screen.findByRole("option", { name: /海边日记\.mp4/ });
    await user.dblClick(video);
    await waitFor(() => expect(getEntry).toHaveBeenCalledWith({ entryId: "v1", expectedSessionId: "s1" }));
  });

  it("R59-F O4: the details dialog renders the locally-known hit before the DRV-04 reply arrives", async () => {
    const user = userEvent.setup();
    let resolveDetail!: (value: DriveEntryDetail) => void;
    const detail = new Promise<DriveEntryDetail>((res) => { resolveDetail = res; });
    const getEntry = vi.fn(() => detail);
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [hit("d1", "拍摄清单.pdf", { category: "doc" })],
        nextCursor: null,
        coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });

    render(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn(), getEntry }}
        query={{ keyword: "拍摄", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    const doc = await screen.findByRole("option", { name: /拍摄清单\.pdf/ });
    await user.dblClick(doc);
    await waitFor(() => expect(getEntry).toHaveBeenCalledWith({ entryId: "d1", expectedSessionId: "s1" }));

    // DRV-04 is still pending, yet the dialog already shows the local hit fields.
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("拍摄清单.pdf")).toBeInTheDocument();
    expect(within(dialog).getByText("10 B")).toBeInTheDocument();
    expect(within(dialog).queryByText("正在读取详细信息…")).not.toBeInTheDocument();
    // UI-R70: the location row is part of the fixed template (skeleton while pending);
    // its navigable link only appears once DRV-04 resolves.
    expect(within(dialog).getByText("文件位置")).toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "根目录" })).not.toBeInTheDocument();

    resolveDetail({
      id: "d1", name: "拍摄清单.pdf", kind: "file", category: "doc",
      sizeBytes: 4096, modifiedAt: "2026-11-22T10:00:00.000Z", createdAt: null, starred: false,
      locationPath: [{ id: null, name: "全部文件" }], folderStats: null,
    });
    await waitFor(() => expect(within(dialog).getByText("文件位置")).toBeInTheDocument());
    expect(within(dialog).getByText("大小")).toBeInTheDocument();
    expect(within(dialog).getByText("4.0 KB")).toBeInTheDocument();
  });
});

import { renderHook, act } from "@testing-library/react";
import { useSearchWorkspace } from "../../src/features/search/hooks/useSearchWorkspace";

describe("useSearchWorkspace folder navigation (E1)", () => {
  it("opens the folder itself for folder hits and the parent folder for file hits", () => {
    const onNavigate = vi.fn();
    const onOpenFolder = vi.fn();
    const { result } = renderHook(() =>
      useSearchWorkspace({
        activePage: "search",
        onNavigate,
        onOpenFolder,
        searchPort: port(),
        sessionId: "s1",
      }),
    );

    // Folder hit with parentId: must open hit.id, not hit.parentId, and carry
    // the hit name so a mirror-miss folder can still navigate instantly (N1).
    act(() => {
      result.current.openSearchFolder({ id: "folder-child", name: "海岸与灯塔", kind: "folder", parentId: "folder-parent" });
    });
    expect(onOpenFolder).toHaveBeenLastCalledWith("folder-child", "海岸与灯塔");

    // Folder hit at root (parentId: null): must open hit.id, not root.
    act(() => {
      result.current.openSearchFolder({ id: "folder-root-child", kind: "folder", parentId: null });
    });
    expect(onOpenFolder).toHaveBeenLastCalledWith("folder-root-child", null);

    // File hit in subfolder: opens its parent folder; the parent name is
    // unknown, so local-only lookup falls back to the network fill.
    act(() => {
      result.current.openSearchFolder({ id: "file-1", kind: "file", parentId: "folder-parent" });
    });
    expect(onOpenFolder).toHaveBeenLastCalledWith("folder-parent", null);

    // File hit at root: navigates to root Files view.
    act(() => {
      result.current.openSearchFolder({ id: "file-root", kind: "file", parentId: null });
    });
    expect(onOpenFolder).toHaveBeenLastCalledWith(null);
    expect(onNavigate).toHaveBeenCalledWith("files");
  });

  // R59-E N3 (SRC-B07/DSP-B05): search only touches the `search` display row.
  it("R59-E N3: view changes write the search key only; the sort memory is never touched", () => {
    const saveView = vi.fn();
    const saveSort = vi.fn();
    const displayModes = {
      loaded: true, version: 0,
      resolve: () => ({ sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true, viewMode: "grid", orderSettingGlobal: false, viewSettingGlobal: false }),
      saveView, saveSort, toggleOrderGlobal: vi.fn(), toggleViewGlobal: vi.fn(),
    };
    const { result } = renderHook(() =>
      useSearchWorkspace({
        activePage: "search",
        onNavigate: vi.fn(),
        onOpenFolder: vi.fn(),
        searchPort: port(),
        sessionId: "s1",
        displayModes: displayModes as never,
      }),
    );
    act(() => result.current.setSearchViewMode("list"));
    expect(saveView).toHaveBeenCalledWith("search", "list");
    expect(saveSort).not.toHaveBeenCalled();
  });
});

// R60-B2b T4 (SRC-B07 / DSP-B05): the results page lives on the `search` row,
// and a folder opened from search (and the way back) leaves every stored folder
// row exactly as it was.
describe("search display row and folder isolation (SRC-B07/DSP-B05)", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  const row = (
    folderKey: string,
    over: Partial<FolderDisplayMode> = {},
  ): FolderDisplayMode => ({
    folderKey,
    sortField: "name",
    sortDirection: "asc",
    pinFoldersTop: true,
    viewType: "grid",
    orderSettingGlobal: false,
    viewSettingGlobal: false,
    updatedAtMs: 10,
    ...over,
  });

  function harness(rows: FolderDisplayMode[]) {
    const stored = new Map(rows.map((entry) => [entry.folderKey, entry]));
    const displayList = vi.fn(async () => ({ entries: [...stored.values()] }));
    const displaySet = vi.fn(async (input: Record<string, unknown>) => {
      const key = String(input.folderKey);
      const previous = stored.get(key);
      const next = {
        folderKey: key,
        sortField: (input.sortField ?? previous?.sortField ?? null) as FolderDisplayMode["sortField"],
        sortDirection: (input.sortDirection ?? previous?.sortDirection ?? null) as FolderDisplayMode["sortDirection"],
        pinFoldersTop: (input.pinFoldersTop ?? previous?.pinFoldersTop ?? null) as boolean | null,
        viewType: (input.viewType ?? previous?.viewType ?? null) as FolderDisplayMode["viewType"],
        orderSettingGlobal: Boolean(input.orderSettingGlobal),
        viewSettingGlobal: Boolean(input.viewSettingGlobal),
        updatedAtMs: 99,
      };
      stored.set(key, next);
      return next;
    });
    const drivePort = { listDirectory: vi.fn(), displayList, displaySet } as unknown as DrivePort;
    return { stored, displaySet, drivePort };
  }

  it("the search row drives the results page and folder rows survive a folder visit", async () => {
    vi.useFakeTimers();
    const trip = row("folder:trip", { sortField: "sizeBytes", sortDirection: "desc", viewType: "list", pinFoldersTop: false });
    const root = row("folder:root", { sortField: "modifiedAt", viewType: "grid" });
    // The `search` row is the only row the results page reads.
    const searchRow = row(SEARCH_DISPLAY_KEY, { sortField: "name", sortDirection: "asc", viewType: "grid" });
    const { stored, displaySet, drivePort } = harness([trip, root, searchRow]);

    const { result: modes } = renderHook(() =>
      useDriveDisplayModes({ sessionId: "s1", drivePort }),
    );
    await act(async () => {
      await Promise.resolve();
    });

    const before = {
      trip: modes.current.resolve("folder:trip"),
      root: modes.current.resolve("folder:root"),
      search: modes.current.resolve(SEARCH_DISPLAY_KEY),
    };
    expect(before.trip.sortField).toBe("sizeBytes");

    const searchPort = port({
      query: vi.fn(async () => ({
        items: [
          hit("f1", "相册文件夹", { kind: "folder", category: "folder", sizeBytes: null }),
          hit("v1", "海边日记.mp4", { category: "video" }),
        ],
        nextCursor: null,
        coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });
    const onOpenFolder = vi.fn();
    const { result: search } = renderHook(() =>
      useSearchWorkspace({
        activePage: "search",
        onNavigate: vi.fn(),
        onOpenFolder,
        searchPort,
        sessionId: "s1",
        displayModes: modes.current,
      }),
    );

    // The `search` row (name asc, list) is what the results page reads and writes.
    act(() => search.current.setSearchViewMode("list"));
    expect(modes.current.resolve(SEARCH_DISPLAY_KEY).viewMode).toBe("list");
    expect(modes.current.resolve(SEARCH_DISPLAY_KEY).sortField).toBe("name");

    // Leave search for a folder hit, then come back.
    act(() =>
      search.current.openSearchFolder({ id: "trip", name: "旅行照片", kind: "folder", parentId: null }),
    );
    expect(onOpenFolder).toHaveBeenCalledWith("trip", "旅行照片");
    await act(async () => {
      vi.advanceTimersByTime(400);
    });

    // Only the search row was ever written; both folder rows are untouched.
    expect(displaySet.mock.calls.map((call) => call[0].folderKey)).toEqual([
      SEARCH_DISPLAY_KEY,
    ]);
    expect(stored.get("folder:trip")).toEqual(trip);
    expect(stored.get("folder:root")).toEqual(root);
    expect(modes.current.resolve("folder:trip")).toEqual(before.trip);
    expect(modes.current.resolve("folder:root")).toEqual(before.root);
  });

  it("the results list renders the hits in the order the search answered them", async () => {
    const { drivePort } = harness([row(SEARCH_DISPLAY_KEY)]);
    const { result: modes } = renderHook(() =>
      useDriveDisplayModes({ sessionId: "s1", drivePort }),
    );
    await act(async () => {
      await Promise.resolve();
    });
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [
          hit("a", "alpha.mp4"),
          hit("b", "bravo.mp4"),
          hit("c", "charlie.mp4"),
        ],
        nextCursor: null,
        coverage: { source: "local", completeness: "complete", reason: null } as SearchCoverage,
      })) as SearchPort["query"],
    });
    render(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "a", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()}
        viewMode={modes.current.resolve(SEARCH_DISPLAY_KEY).viewMode}
      />,
    );
    await screen.findByText("alpha.mp4");
    const order = Array.from(document.querySelectorAll("[data-entry-id]")).map(
      (node) => node.getAttribute("data-entry-id"),
    );
    expect(order).toEqual(["a", "b", "c"]);
  });

  it("GAP-SRC-1: shows muted fallback notice only when sortApplied=false and sort != modified-desc", async () => {
    const queryFn = vi.fn(async () => ({
      items: [hit("a", "alpha.mp4")],
      nextCursor: null,
      coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
      sortApplied: false,
    }));
    const searchPort = port({ query: queryFn });

    const { rerender } = render(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "a", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        sort={{ sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true }}
        onChangeSort={vi.fn()}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    await screen.findByText("alpha.mp4");
    expect(screen.queryByText("结果较多，已按修改时间排列")).toBeNull();

    rerender(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "a", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        sort={{ sortField: "name", sortDirection: "asc", foldersFirst: true }}
        onChangeSort={vi.fn()}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    await screen.findByText("结果较多，已按修改时间排列");
  });

  it("GAP-SRC-1: changing search sort re-queries page 1", async () => {
    const queryFn = vi.fn(async (_input: unknown) => ({
      items: [hit("a", "alpha.mp4")],
      nextCursor: null,
      coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
      sortApplied: true,
    }));
    const searchPort = port({ query: queryFn });
    const onChangeSort = vi.fn();

    const { rerender } = render(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "a", filter: null, token: 1 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        sort={{ sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true }}
        onChangeSort={onChangeSort}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    await screen.findByText("alpha.mp4");
    expect(queryFn).toHaveBeenCalledTimes(1);

    await userEvent.click(screen.getByRole("button", { name: "排序" }));
    await userEvent.click(screen.getByRole("menuitemradio", { name: "名称（升序）" }));
    expect(onChangeSort).toHaveBeenCalledWith({ sortField: "name", sortDirection: "asc" });

    rerender(
      <SearchResultsPage
        sessionId="s1"
        active
        port={searchPort}
        drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "a", filter: null, token: 2 }}
        indexStatus={{
          phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null },
          scannedDirectories: 3, indexedEntries: 9, supportedFilters: [], lastError: null,
        }}
        sort={{ sortField: "name", sortDirection: "asc", foldersFirst: true }}
        onChangeSort={onChangeSort}
        onRebuild={vi.fn()}
        onCancelRebuild={vi.fn()}
        onFilterChange={vi.fn()}
        onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    await waitFor(() => expect(queryFn).toHaveBeenCalledTimes(2));
    expect(queryFn.mock.calls[1]?.[0]).toMatchObject({ keyword: "a", cursor: undefined });
  });
});
