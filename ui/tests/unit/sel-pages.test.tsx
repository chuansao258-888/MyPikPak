import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { PinnedEntriesPage } from "../../src/features/files/components/PinnedEntriesPage";
import { SearchResultsHeader } from "../../src/features/search/components/SearchResultsPage/header";
import { createSearchState } from "../../src/features/search/state/reducer";
import type { SearchHit, SearchPageState } from "../../src/features/search/state/types";
import { toggleSelectAllTrash } from "../../src/features/trash/state/reducer";
import type { TrashEntry, TrashState } from "../../src/features/trash/state/types";
import type { LocalPin } from "../../src/features/files/state/types";

const pin = (id: string): LocalPin => ({
  entryId: id, parentId: null, name: `固定项 ${id}`, entryKind: "file", category: "doc", pinnedAt: 1,
});

describe("SEL-1 pages · PinnedEntriesPage select-all", () => {
  it("pins_toggle_all_selects_actual_rows_and_clear_restores", async () => {
    render(<PinnedEntriesPage pins={[pin("p1"), pin("p2"), pin("p3")]} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    const allButton = screen.getByRole("button", { name: /^全选/ });
    expect(allButton).toBeEnabled();
    fireEvent.click(allButton);
    const options = screen.getAllByRole("option");
    expect(options).toHaveLength(3);
    // SEL-R3 + UX-01: the toggle takes effect in the same paint.
    for (const option of options) expect(option).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("已选 3 项")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /取消全选/ }));
    for (const option of options) expect(option).toHaveAttribute("aria-selected", "false");
    expect(screen.queryByLabelText(/已选/)).not.toBeInTheDocument();
  });

  it("pins_toggle_all_resets_anchor_so_shift_cannot_extend_the_old_pick", () => {
    render(<PinnedEntriesPage pins={[pin("p1"), pin("p2"), pin("p3")]} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    const [first, , third] = screen.getAllByRole("option");
    fireEvent.click(first!);
    fireEvent.click(screen.getByRole("button", { name: /^全选/ }));
    // SEL-R3: anchor reset → this shift-click collapses to a single pick instead of a range.
    fireEvent.click(third!, { shiftKey: true });
    expect(third).toHaveAttribute("aria-selected", "true");
    expect(first).toHaveAttribute("aria-selected", "false");
    expect(screen.getByLabelText("已选 1 项")).toBeInTheDocument();
  });

  it("pins_shift_range_still_extends_after_a_plain_pick", () => {
    render(<PinnedEntriesPage pins={[pin("p1"), pin("p2"), pin("p3")]} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    const [first, , third] = screen.getAllByRole("option");
    fireEvent.click(first!);
    fireEvent.click(third!, { shiftKey: true });
    for (const option of [first, third]) expect(option).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("已选 3 项")).toBeInTheDocument();
  });

  it("pins_shrinking_list_prunes_stale_selection_no_hidden_ids", () => {
    const { rerender } = render(<PinnedEntriesPage pins={[pin("p1"), pin("p2"), pin("p3")]} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: /^全选/ }));
    rerender(<PinnedEntriesPage pins={[pin("p1"), pin("p2")]} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    // SEL-R3: only visible rows count; the group is still "all of the filtered view".
    expect(screen.getByLabelText("已选 2 项")).toBeInTheDocument();
    for (const option of screen.getAllByRole("option")) expect(option).toHaveAttribute("aria-selected", "true");
    const unpin = vi.fn();
    rerender(<PinnedEntriesPage pins={[pin("p1"), pin("p2")]} onOpen={vi.fn()} onUnpin={unpin} />);
    fireEvent.click(screen.getByRole("button", { name: /^取消固定$/ }));
    expect(unpin).toHaveBeenCalledWith(["p1", "p2"]);
  });

  it("pins_empty_list_disables_toggle_all", () => {
    render(<PinnedEntriesPage pins={[]} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    expect(screen.getByText("尚无固定的项目")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^全选/ })).toBeDisabled();
  });
});

describe("SEL-1 pages · search results header", () => {
  const hit = (id: string): SearchHit => ({
    id, name: id, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: "2026-12-01T00:00:00Z",
    starred: false, parentId: null, locationLabel: "/", matchedRanges: [],
  });
  const baseState = (items: SearchHit[], selectedIds: string[]): SearchPageState => ({
    ...createSearchState("session-1"), keyword: "海边", loadStatus: "ready", items, selectedIds, selectionAnchorId: "a",
  });

  const renderHeader = (state: SearchPageState, onSelectAll = vi.fn()) => {
    render(<SearchResultsHeader state={state} indexStatus={null} onRebuild={vi.fn()} onCancelRebuild={vi.fn()}
      onFilterChange={vi.fn()} sort={{ sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true }}
      viewMode="list" onClearSelection={vi.fn()} onSelectAll={onSelectAll} />);
    return onSelectAll;
  };

  it("search_toggle_all_replaces_with_loaded_ids_in_display_order", () => {
    const onSelectAll = renderHeader(baseState([hit("a"), hit("b"), hit("c")], []));
    fireEvent.click(screen.getByRole("button", { name: /^全选/ }));
    expect(onSelectAll).toHaveBeenCalledWith(["a", "b", "c"]);
  });

  it("search_toggle_all_clears_on_exact_all_and_disables_when_empty", () => {
    const onSelectAll = renderHeader(baseState([hit("a"), hit("b")], ["a", "b"]));
    fireEvent.click(screen.getByRole("button", { name: /取消全选/ }));
    expect(onSelectAll).toHaveBeenCalledWith([]);
    const emptySpy = renderHeader(baseState([], []));
    expect(screen.getAllByRole("button", { name: /^全选/ }).at(-1)).toBeDisabled();
    fireEvent.click(screen.getAllByRole("button", { name: /^全选/ }).at(-1)!);
    expect(emptySpy).not.toHaveBeenCalled();
  });
});

describe("SEL-1 pages · trash select-all reducer", () => {
  const entry = (id: string): TrashEntry => ({
    id, name: id, kind: "file", category: "doc", sizeBytes: 1, deletedAt: null,
    originalParentId: null, originalPathLabel: "/", retentionLabel: null,
  });
  const trashState = (items: TrashEntry[], selectedIds: string[], selectionAnchorId: string | null = null): TrashState => ({
    sessionId: "session-1", viewMode: "list", items, selectedIds, selectionAnchorId,
    requestEpoch: 1, inFlight: null, seenCursors: [], nextCursor: null,
    loadStatus: "ready", paginationStatus: "exhausted", error: null,
    discoveredTotalCount: items.length, scopeEpoch: 0,
  });

  it("trash_toggle_all_selects_loaded_order_then_clears_on_exact_all", () => {
    const items = [entry("a"), entry("b"), entry("c")];
    const all = toggleSelectAllTrash(trashState(items, ["a"], "a"));
    expect(all.selectedIds).toEqual(["a", "b", "c"]);
    // SEL-R3: anchor reset on the group toggle.
    expect(all.selectionAnchorId).toBeNull();
    const cleared = toggleSelectAllTrash(all);
    expect(cleared.selectedIds).toEqual([]);
  });

  it("trash_partial_or_stale_selection_selects_all_instead_of_clearing", () => {
    const items = [entry("a"), entry("b"), entry("c")];
    expect(toggleSelectAllTrash(trashState(items, ["a", "x"])).selectedIds).toEqual(["a", "b", "c"]);
  });

  it("trash_ten_thousand_ids_toggle_completes_without_nested_includes", () => {
    const items = Array.from({ length: 10_000 }, (_, index) => entry(`t${index}`));
    const all = toggleSelectAllTrash(trashState(items, ["t0"], "t0"));
    expect(all.selectedIds).toHaveLength(10_000);
    const cleared = toggleSelectAllTrash(all);
    expect(cleared.selectedIds).toEqual([]);
  });
});
