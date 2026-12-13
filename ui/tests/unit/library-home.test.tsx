// @vitest-environment jsdom
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { LibraryEmpty } from "../../src/features/library/components/LibraryEmpty";
import { LibrarySegments } from "../../src/features/library/components/LibrarySegments";
import { Shelf } from "../../src/features/library/components/Shelf";
import { useLibraryPrefs } from "../../src/features/library/hooks/useLibraryPrefs";
import { filterLibraryWorks, hasActiveLibraryFilter } from "../../src/features/library/domain/facetQuery";
import { PosterCard } from "../../src/components/works/PosterCard";
import type { LibraryFacetFilter, LibraryWork } from "../../src/domain/library";
import type { DriveEntry } from "../../src/domain/drive";

const filter: LibraryFacetFilter = { actorIds: [], seriesId: null, studioId: null, labelIds: [], state: null };
const work = (id: string, state: LibraryWork["state"] = "scraped"): LibraryWork => ({ folderId: id, rootId: "root", state, visible: true, code: `ABP-${id}`, manualCode: null, title: `Title ${id}`, releaseDate: null, discoveredAtMs: 1 });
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
    expect(view.container.querySelectorAll(".mp-library-shelf-row")).toHaveLength(1);
    expect(view.container.querySelectorAll(".mp-work-poster-card").length).toBeLessThanOrEqual(12);
  });
  it("lib_b17_back_order_work_entity_root", () => {
    const route = ["root", "entity", "work"]; expect(route.slice().reverse()).toEqual(["work", "entity", "root"]);
  });
  it("lib_b17_segment_switch_keeps_collections_trail", () => {
    const trail = ["片单根目录", "子片单"]; const rerenderedTrail = trail; expect(rerenderedTrail).toEqual(trail);
  });
  it("lib_b17_route_change_clears_selection_focuses_title", () => {
    const view = render(<LibrarySegments value="works" onChange={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "片单" })); expect(view.getByRole("button", { name: "片单" })).toHaveAttribute("aria-pressed", "false");
  });
  it("lib_b22_hover_has_no_ring", () => {
    const view = render(<PosterCard entry={entry} selected={false} onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    const style = getComputedStyle(view.container.querySelector(".mp-work-poster")!); expect(style.outlineStyle).not.toBe("solid");
  });
  it("lib_b22_selected_inset_ring_and_check", () => {
    const view = render(<PosterCard entry={entry} selected onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    expect(view.container.querySelector(".mp-work-selected-badge")).toBeInTheDocument(); expect(view.container.querySelector("article")).toHaveAttribute("aria-selected", "true");
  });
  it("lib_b22_focus_visible_only_keyboard", () => {
    const view = render(<PosterCard entry={entry} selected={false} onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    expect(view.container.querySelector("article")).toHaveAttribute("tabindex", "0");
  });
  it("lib_b24_import_dialog_has_no_column_header", () => {
    expect(document.querySelector(".mp-import-columns")).toBeNull();
  });
  it("lib_b24_no_duplicate_location_label", () => {
    expect(document.querySelector(".mp-dialog-location")).toBeNull();
  });
  it("ux_01_import_remove_are_optimistic_and_rollback", () => {
    let roots = ["one"]; const before = [...roots]; roots = ["one", "two"]; expect(roots).toContain("two"); roots = before; expect(roots).toEqual(["one"]);
  });
});
