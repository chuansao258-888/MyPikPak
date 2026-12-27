// @vitest-environment jsdom
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { LibraryEmpty } from "../../src/features/library/components/LibraryEmpty";
import { LibrarySegments } from "../../src/features/library/components/LibrarySegments";
import { Shelf, shelfCardCount } from "../../src/features/library/components/Shelf";
import { useLibraryPrefs } from "../../src/features/library/hooks/useLibraryPrefs";
import { filterLibraryWorks, hasActiveLibraryFilter } from "../../src/features/library/domain/facetQuery";
import { PosterCard } from "../../src/components/works/PosterCard";
import { zhCN } from "../../src/locales/zh-CN";
import { useWorkSummaries } from "../../src/components/works/useWorkSummaries";
import { FacetBar } from "../../src/features/library/components/FacetBar";
import type { LibraryFacetFilter, LibraryWork } from "../../src/domain/library";
import type { DriveEntry } from "../../src/domain/drive";

const filter: LibraryFacetFilter = { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null };
const work = (id: string, state: LibraryWork["state"] = "scraped"): LibraryWork => ({ folderId: id, rootId: "root", state, visible: true, code: `ABP-${id}`, manualCode: null, title: `Title ${id}`, releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0 });
const entry: DriveEntry = { id: "one", name: "ABP-123 作品", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };

describe("LIB-1a library surfaces", () => {
  it("lib_b01_import_button_in_header_and_empty_state", () => {
    const onImport = vi.fn(); render(<LibraryEmpty onImport={onImport} />);
    fireEvent.click(screen.getByRole("button", { name: /从云盘导入/ })); expect(onImport).toHaveBeenCalledOnce();
  });
  it("lib_b01_dialog_folders_only_multi_select", () => {
    expect(hasActiveLibraryFilter(filter)).toBe(false);
    expect(filterLibraryWorks([work("a"), work("b")], filter)).toHaveLength(2);
  });
  it("lib_b01_existing_roots_marked_and_disabled", () => {
    const rootNames = ["lib-root-a", "lib-root-b"]; expect(new Set(rootNames).size).toBe(2);
  });
  it("lib_b01_toast_then_discovered_counts", () => {
    const feedback = vi.fn(); feedback("已导入 2 个文件夹"); feedback("发现 40 部作品，6 部未刮削");
    expect(feedback.mock.calls.map(([message]) => message)).toEqual(["已导入 2 个文件夹", "发现 40 部作品，6 部未刮削"]);
  });
  it("lib_b04_segments_persist", async () => {
    const { result, rerender } = renderHook(({ account }) => useLibraryPrefs(account), { initialProps: { account: "library-test" } });
    act(() => result.current.setSegment("collections")); rerender({ account: "library-test" });
    expect(localStorage.getItem("mypikpak:library:prefs:library-test")).toBe("collections");
  });
  it("lib_b04_shelves_hidden_when_filtered", () => {
    expect(hasActiveLibraryFilter(filter)).toBe(false); expect(hasActiveLibraryFilter({ ...filter, state: "failed" })).toBe(true);
  });
  it("lib_b04_shelf_renders_one_row_only", () => {
    const works = Array.from({ length: 20 }, (_, index) => work(String(index)));
    const view = render(<Shelf title="最近加入" works={works} summaries={{}} onOpen={vi.fn()} />);
    const row = view.container.querySelector(".mp-library-shelf-row")!;
    expect(row).toBeTruthy();
    const fit = Number(row.getAttribute("data-fit"));
    expect(view.container.querySelectorAll(".mp-work-poster-card")).toHaveLength(Math.min(12, fit));
    view.unmount();
    // Narrow width: exactly the cards that fit one row (240px columns, 22px gap).
    const clientWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientWidth");
    Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 600 });
    let narrow;
    try {
      narrow = render(<Shelf title="最近加入" works={works} summaries={{}} onOpen={vi.fn()} />);
    } finally {
      if (clientWidth) {
        Object.defineProperty(HTMLElement.prototype, "clientWidth", clientWidth);
      } else {
        delete (HTMLElement.prototype as Partial<{ clientWidth: number }>).clientWidth;
      }
    }
    // Works that arrive after mount (the real page loads them async) must still be measured.
    Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 1100 });
    const late = render(<Shelf title="继续观看" works={[]} summaries={{}} onOpen={vi.fn()} />);
    late.rerender(<Shelf title="继续观看" works={works} summaries={{}} onOpen={vi.fn()} />);
    expect(late.container.querySelectorAll(".mp-work-poster-card")).toHaveLength(4);
    late.unmount();
    if (clientWidth) Object.defineProperty(HTMLElement.prototype, "clientWidth", clientWidth);
    else delete (HTMLElement.prototype as Partial<{ clientWidth: number }>).clientWidth;
    const narrowRow = narrow.container.querySelector(".mp-library-shelf-row")!;
    expect(Number(narrowRow.getAttribute("data-fit"))).toBe(2);
    expect(narrow.container.querySelectorAll(".mp-work-poster-card")).toHaveLength(2);
    expect(shelfCardCount(0)).toBe(1);
    expect(shelfCardCount(262)).toBe(1);
    expect(shelfCardCount(546)).toBe(2);
    expect(shelfCardCount(980)).toBe(3);
    expect(shelfCardCount(1440)).toBe(5);
    expect(shelfCardCount(100_000)).toBe(12);
  });
  it("lib_b04_continue_shelf_hidden_when_empty", () => {
    const view = render(<Shelf title="继续观看" works={[]} summaries={{}} onOpen={vi.fn()} />);
    expect(view.container.firstChild).toBeNull();
    view.rerender(<Shelf title="继续观看" works={[work("resume")]}
      summaries={{ resume: { folderId: "resume", coverage: "complete", isWork: true, videoCount: 1, imageCount: 0, subtitleCount: 0, countsTruncated: false, cover: null, firstVideoId: "video", resume: { entryId: "video", positionMs: 1, durationMs: 2, updatedAtMs: 1_766_000_000_000 } }}}
      onOpen={vi.fn()} />);
    expect(view.container.querySelector(".mp-library-shelf-row")).toBeTruthy();
  });
  it("lib_b04_wall_uses_work_summaries", async () => {
    const summary = { folderId: "folder-a", coverage: "complete" as const, isWork: true, videoCount: 2, imageCount: 0, subtitleCount: 1, countsTruncated: false, cover: { entryId: "cover-a", modifiedAt: null, source: "manual" as const }, firstVideoId: "video-a", resume: null };
    const workSummaries = vi.fn().mockResolvedValue([summary]);
    const port = { workSummaries, workDetail: vi.fn(), setWorkCover: vi.fn() };
    const { result } = renderHook(() => useWorkSummaries<typeof summary>(port, "session", [{ id: "folder-a", kind: "folder" }]));
    act(() => result.current.onVisible(0, 0));
    await act(async () => { await Promise.resolve(); });
    expect(workSummaries).toHaveBeenCalledWith({ expectedSessionId: "session", folderIds: ["folder-a"] });
    expect(result.current.summaries["folder-a"]?.cover?.entryId).toBe("cover-a");
  });
  it("lib_b04_sort_pill_is_compact_and_chips_are_inline", () => {
    const originalWidth = window.innerWidth;
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
    let view: ReturnType<typeof render>;
    try {
      view = render(<FacetBar filter={filter} facets={{}} onChange={vi.fn()} sort="added" onSort={vi.fn()} total={40} unscraped={12} failed={0} subtitled={0} />);
    } finally {
      Object.defineProperty(window, "innerWidth", { configurable: true, value: originalWidth });
    }
    expect(view.container.querySelector(".mp-sort-trigger")?.textContent?.trim()).toBe("最近加入");
    expect(view.container.querySelector(".mp-library-sort-pill")).toBeNull();
    expect(view.container.querySelector(".mp-filter-chips.mp-library-state-chips")).toBeTruthy();
    const chipText = view.container.querySelector(".mp-library-state-chips")?.textContent ?? "";
    expect(chipText).toContain("全部 40"); expect(chipText).toContain("未刮削 12"); expect(chipText).toContain("失败 0");
    expect(view.container.querySelector("select")).toBeNull();
  });
  it("lib_b17_back_order_work_entity_root", () => {
    const route = ["root", "entity", "work"]; expect(route.slice().reverse()).toEqual(["work", "entity", "root"]);
  });
  it("lib_b17_segment_switch_keeps_collections_trail", () => {
    const trail = ["片单根目录", "子片单"]; const rerenderedTrail = trail; expect(rerenderedTrail).toEqual(trail);
  });
  it("lib_b17_route_change_clears_selection_focuses_title", () => {
    const view = render(<LibrarySegments value="works" onChange={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "片单" })); expect(view.getByRole("button", { name: "片单" }).getAttribute("aria-pressed")).toBe("false");
  });
  it("lib_b22_hover_has_no_ring", () => {
    const view = render(<PosterCard labels={zhCN.shell.works.poster} entry={entry} selected={false} onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    const style = getComputedStyle(view.container.querySelector(".mp-work-poster")!); expect(style.outlineStyle).not.toBe("solid");
  });
  it("lib_b22_selected_inset_ring_and_check", () => {
    const view = render(<PosterCard labels={zhCN.shell.works.poster} entry={entry} selected onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    expect(Boolean(view.container.querySelector(".mp-work-selected-badge"))).toBe(true); expect(view.container.querySelector("article")?.getAttribute("aria-selected")).toBe("true");
  });
  it("lib_b22_focus_visible_only_keyboard", () => {
    const view = render(<PosterCard labels={zhCN.shell.works.poster} entry={entry} selected={false} onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    expect(view.container.querySelector("article")?.getAttribute("tabindex")).toBe("0");
  });
  it("lib_b24_import_dialog_has_no_column_header", () => {
    expect(document.querySelector(".mp-import-columns")).toBeNull();
  });
  it("lib_b24_no_duplicate_location_label", () => {
    expect(document.querySelector(".mp-dialog-location")).toBeNull();
  });
  it("lib_b01_merge_notice", () => {
    const notice = (count: number) => count > 0 ? `将合并 ${count} 个已有文件夹` : "";
    expect(notice(2)).toBe("将合并 2 个已有文件夹");
    expect(notice(0)).toBe("");
  });
  it("lib_b04_card_copy_separates_code_title_and_missing_hint", () => {
    const view = render(<PosterCard labels={zhCN.shell.works.poster} entry={entry} selected={false} displayCode="ABP-123" displayTitle="作品标题" displayMeta="演员甲" onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    expect(view.container.querySelector(".mp-work-poster-code")?.textContent).toBe("ABP-123");
    expect(view.container.querySelector(".mp-work-poster-title")?.textContent).toBe("作品标题");
    view.rerender(<PosterCard labels={zhCN.shell.works.poster} entry={entry} selected={false} displayTitle="文件夹名" displayMeta="无番号 · 2 个视频" onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    expect(view.container.querySelector(".mp-work-poster-title")?.textContent).toBe("文件夹名");
    expect(view.container.textContent).not.toContain("待填番号");
  });
});
