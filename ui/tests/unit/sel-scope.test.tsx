import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SelectAllButton } from "../../src/components";
import { areAllSelected } from "../../src/components/SelectAllButton";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import { clearFacetSnapshots } from "../../src/features/files/state/facetSnapshots";

const selectAllLabel = (allSelected: boolean) => (allSelected ? "取消全选" : "全选");
const entry = (id: string): DriveEntry => ({
  id, name: id, kind: "file", category: "video", sizeBytes: 1, modifiedAt: "2026-11-20T10:00:00Z", starred: false,
});

describe("SEL-R2/R3 shared SelectAllButton scope", () => {
  it("sel_r2a_empty_disabled_and_label_follows_exact_all", () => {
    const onChange = vi.fn();
    render(<SelectAllButton label={selectAllLabel} ids={[]} selectedIds={[]} onChange={onChange} />);
    const button = screen.getByRole("button", { name: "全选" });
    expect(button).toBeDisabled();
    fireEvent.click(button);
    expect(onChange).not.toHaveBeenCalled();

    render(<SelectAllButton label={selectAllLabel} ids={["a", "b"]} selectedIds={["a"]} onChange={onChange} />);
    const partial = screen.getAllByRole("button", { name: "全选" }).at(-1)!;
    expect(partial).not.toBeDisabled();

    render(<SelectAllButton label={selectAllLabel} ids={["a", "b"]} selectedIds={["a", "b"]} onChange={onChange} />);
    const done = screen.getByRole("button", { name: "取消全选" });
    expect(done).not.toBeDisabled();
  });

  it("sel_r3a_replace_keeps_filtered_display_order_no_union_no_hidden", () => {
    const onChange = vi.fn();
    // Filtered display order is whatever `ids` says (here descending against insertion).
    render(<SelectAllButton label={selectAllLabel} ids={["c", "a", "b"]} selectedIds={["z-old"]} onChange={onChange} />);
    fireEvent.click(screen.getByRole("button", { name: "全选" }));
    expect(onChange).toHaveBeenLastCalledWith(["c", "a", "b"]);
  });

  it("sel_r3b_exact_all_clears_appended_rows_reselect", () => {
    const onChange = vi.fn();
    // One live button throughout (SEL-F2): state transitions go through rerender, so no
    // stale duplicate 全选/取消全选 buttons can poison the role lookups.
    const { rerender } = render(<SelectAllButton label={selectAllLabel} ids={["a", "b"]} selectedIds={["a", "b"]} onChange={onChange} />);
    fireEvent.click(screen.getByRole("button", { name: "取消全选" }));
    expect(onChange).toHaveBeenLastCalledWith([]);

    // Stale leftovers outside the loaded scope are not "all": the click replaces with the scope.
    rerender(<SelectAllButton label={selectAllLabel} ids={["a", "b"]} selectedIds={["a", "b", "gone"]} onChange={onChange} />);
    expect(screen.getByRole("button", { name: "全选" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "全选" }));
    expect(onChange).toHaveBeenLastCalledWith(["a", "b"]);

    // Rows appended after a full selection: the original two stay selected, the button reads
    // 全选 again, and the next click replaces with the whole scope — original rows included,
    // never a union with out-of-scope leftovers.
    rerender(<SelectAllButton label={selectAllLabel} ids={["a", "b", "c"]} selectedIds={["a", "b"]} onChange={onChange} />);
    expect(screen.getByRole("button", { name: "全选" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "全选" }));
    expect(onChange).toHaveBeenLastCalledWith(["a", "b", "c"]);
  });

  it("sel_r3c_prop_disabled_sticks_even_with_ids", () => {
    render(<SelectAllButton label={selectAllLabel} ids={["a"]} selectedIds={[]} onChange={vi.fn()} disabled />);
    expect(screen.getByRole("button", { name: "全选" })).toBeDisabled();
  });

  it("sel_r3d_10k_scope_decides_within_16ms", () => {
    const ids = Array.from({ length: 10_000 }, (_, i) => `f${10_000 - i}`);
    const selectedAll = [...ids];
    const partial = ids.slice(0, 5_000);

    // Time the production membership computation only (SEL-F2) — not jsdom renders or role lookups.
    const decide = () => `${areAllSelected(ids, partial)}|${areAllSelected(ids, selectedAll)}`;
    decide(); // warm run so JIT/first-call costs are excluded
    const runs: number[] = [];
    for (let i = 0; i < 5; i += 1) {
      const t0 = performance.now();
      decide();
      runs.push(performance.now() - t0);
    }
    const median = [...runs].sort((a, b) => a - b)[Math.floor(runs.length / 2)]!;
    expect(median).toBeLessThan(16);

    // Exact membership: partial is not "all", the full scope is.
    expect(areAllSelected(ids, partial)).toBe(false);
    expect(areAllSelected(ids, selectedAll)).toBe(true);

    // Same decisions drive the button: replace-with-scope, then clear.
    const onChange = vi.fn();
    const view = render(<SelectAllButton label={selectAllLabel} ids={ids} selectedIds={partial} onChange={onChange} />);
    fireEvent.click(view.getByRole("button", { name: "全选" }));
    expect(onChange).toHaveBeenLastCalledWith(ids);
    view.unmount();

    const onChangeDone = vi.fn();
    const done = render(<SelectAllButton label={selectAllLabel} ids={ids} selectedIds={selectedAll} onChange={onChangeDone} />);
    fireEvent.click(done.getByRole("button", { name: "取消全选" }));
    expect(onChangeDone).toHaveBeenLastCalledWith([]);
    done.unmount();
  });
});

describe("SEL-R2 files header: 全选 before the summary, scope = loaded rows", () => {
  const drivePortWith = (ids: string[]): DrivePort => ({
    listDirectory: async () => ({ items: ids.map((id) => entry(id)), nextCursor: null }),
  });

  const waitForCaption = async (count: number) => {
    for (let i = 0; i < 50; i += 1) {
      const caption = document.querySelector(`.mp-selection-header [aria-label="已选 ${count} 项"]`);
      if (caption) return caption;
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    return null;
  };

  const filesShell = (drivePort: DrivePort) => (
    <div className="mp-content-scroll" data-testid="content-scroll">
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} facet={null} onSessionChanged={vi.fn()} />
    </div>
  );

  it("sel_r2b_files_selectall_replaces_then_clears_and_sits_before_summary", async () => {
    clearFacetSnapshots();
    render(filesShell(drivePortWith(["a.mp4", "b.mp4", "c.mp4"])));
    await screen.findByText("a.mp4");

    const button = screen.getByRole("button", { name: "全选" });
    // Partial via one row first: 全选 replaces with the whole loaded scope (已选 3 项).
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 b.mp4" }));
    fireEvent.click(button);
    expect(await waitForCaption(3)).toBeTruthy();
    expect(screen.getByRole("button", { name: "取消全选" })).toBeTruthy();

    const summary = document.querySelector<HTMLElement>(".mp-selection-header")!;
    const order = (screen.getByRole("button", { name: "取消全选" }).compareDocumentPosition(summary) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
    expect(order).toBe(true);

    // Clear keeps the anchor reset (a later shift-click cannot reach across the old anchor).
    fireEvent.click(screen.getByRole("button", { name: "取消全选" }));
    expect(document.querySelector(".mp-selection-header")).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 c.mp4" }));
    expect(await waitForCaption(1)).toBeTruthy();
  });
});
