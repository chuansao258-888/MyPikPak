import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  SearchResultsPage,
  createSearchState,
  beginSearch,
  beginLoadMore,
  settleSearch,
  highlightSegments,
  parseSearchResult,
  type SearchPort,
  type SearchFilter,
  type SearchCoverage,
} from "../../src/features/search";

const hit = (id: string, name: string, overrides = {}) => ({
  id, name, kind: "file" as const, category: "video" as const, sizeBytes: 10,
  modifiedAt: "2026-11-22T10:00:00.000Z", starred: false, parentId: "p1",
  locationLabel: "全部文件 / 旅行照片", matchedRanges: [], ...overrides,
});

function port(overrides: Partial<SearchPort> = {}): SearchPort {
  return {
    query: vi.fn(async () => ({ items: [], nextCursor: null, coverage: { source: "local" as const, completeness: "complete" as const, reason: null } })),
    historyList: vi.fn(async () => []),
    historyRemove: vi.fn(async () => []),
    historyClear: vi.fn(async () => []),
    indexStatus: vi.fn(async () => ({
      phase: "active" as const, generation: 1, coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
      scannedDirectories: 3, indexedEntries: 9,
      supportedFilters: ["starred", "audio", "image", "video", "folder", "shared", "uploaded"] as SearchFilter[],
      lastError: null,
    })),
    rebuild: vi.fn(async () => ({
      phase: "building" as const, generation: 2, coverage: { source: "none" as const, completeness: "none" as const, reason: null },
      scannedDirectories: 0, indexedEntries: 0, supportedFilters: [], lastError: null,
    })),
    cancelRebuild: vi.fn(async () => ({
      phase: "failed" as const, generation: 2, coverage: { source: "none" as const, completeness: "none" as const, reason: null },
      scannedDirectories: 0, indexedEntries: 0, supportedFilters: [], lastError: "cancelled",
    })),
    ...overrides,
  };
}

function renderPage(searchPort: SearchPort, query = { keyword: "海边", filter: null, token: 1 }) {
  return render(
    <SearchResultsPage
      sessionId="s1"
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
  it("renders hits with <mark> highlighting, the coverage tag and location labels", async () => {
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
    expect(screen.getByText("本地索引 · 部分结果")).toBeInTheDocument();
    expect(screen.getByText(/全部文件 \/ 旅行照片/)).toBeInTheDocument();
  });

  it("keeps the partial-coverage tag even for zero results", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [], nextCursor: null,
        coverage: { source: "local" as const, completeness: "partial" as const, reason: "limit" as const },
      })) as SearchPort["query"],
    });
    renderPage(searchPort, { keyword: "不存在", filter: null, token: 7 });
    await screen.findByText("没有匹配结果");
    expect(screen.getByText("本地索引 · 部分结果")).toBeInTheDocument();
  });

  it("shows the not-built empty state with a rebuild entry when the first generation is pending", async () => {
    const searchPort = port({
      query: vi.fn(async () => ({
        items: [], nextCursor: null, coverage: { source: "none", completeness: "none", reason: null },
      })) as SearchPort["query"],
    });
    const onRebuild = vi.fn();
    render(
      <SearchResultsPage sessionId="s1" port={searchPort} drivePort={{ listDirectory: vi.fn() }}
        query={{ keyword: "海边", filter: null, token: 1 }}
        indexStatus={{
          phase: "not_built", generation: null, coverage: { source: "none", completeness: "none", reason: null },
          scannedDirectories: 0, indexedEntries: 0, supportedFilters: [], lastError: null,
        }}
        onRebuild={onRebuild} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()} onOpenFolder={vi.fn()}
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("本地索引尚未完成");
    fireEvent.click(screen.getByRole("button", { name: "重建索引" }));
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
    expect(screen.getByRole("button", { name: "重试加载" })).toBeInTheDocument();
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
      <SearchResultsPage sessionId="s1" port={searchPort} drivePort={{ listDirectory: vi.fn() }}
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
      <SearchResultsPage sessionId="s1" port={searchPort} drivePort={{ listDirectory: vi.fn() }}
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
});
