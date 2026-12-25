import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { CollectionPageHeader } from "../../src/features/collections/components/CollectionPageHeader";

const props = {
  tree: [{ collectionId: "collection", parentId: null, name: "影库", itemCount: 0, directItemCount: 0, createdAtMs: 0, updatedAtMs: 0 }],
  activeId: "collection", view: "grid" as const, filter: "", sortField: "addedAt" as const, sortDirection: "desc" as const,
  includeDescendants: false, onView: vi.fn(), onFilter: vi.fn(), onSort: vi.fn(), onIncludeDescendants: vi.fn(),
  onSelect: vi.fn(), onOverview: vi.fn(), onBack: vi.fn(), trail: [] as { id: string; name: string }[], onTrail: vi.fn(),
  work: null, workCount: 0,
};

describe("CollectionPageHeader import trigger COL-4-R4", () => {
  it("renders 导入… only when a handler is provided and collection controls are shown", () => {
    const { rerender } = render(<CollectionPageHeader {...props} />);
    expect(screen.queryByRole("button", { name: "导入…" })).not.toBeInTheDocument();
    const onImport = vi.fn();
    rerender(<CollectionPageHeader {...props} onImport={onImport} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    expect(onImport).toHaveBeenCalledOnce();
    rerender(<CollectionPageHeader {...props} onImport={onImport} trail={[{ id: "folder", name: "子目录" }]} />);
    expect(screen.queryByRole("button", { name: "导入…" })).not.toBeInTheDocument();
  });
});

describe("CollectionPageHeader shared controls (LIB-B28)", () => {
  it("lib_b28_single_h1", () => {
    const { rerender } = render(<CollectionPageHeader {...props} hostedInLibrary />);
    expect(screen.queryByRole("heading", { level: 1 })).toBeNull();
    expect(screen.getByRole("heading", { name: "影库", level: 2 })).toBeTruthy();
    rerender(<CollectionPageHeader {...props} />);
    expect(screen.getByRole("heading", { name: "影库", level: 1 })).toBeTruthy();
  });

  it("uses the shared 导入… action, ViewToggle, BackButton and Checkbox", () => {
    const onImport = vi.fn();
    const onView = vi.fn();
    const onIncludeDescendants = vi.fn();
    render(<CollectionPageHeader {...props} onImport={onImport} onView={onView} onIncludeDescendants={onIncludeDescendants} />);
    expect(screen.getByRole("button", { name: "导入…" }).className).toContain("mp-header-action");
    expect(screen.getByRole("button", { name: "返回" }).className).toContain("mp-cinema-back");
    fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
    expect(onView).toHaveBeenCalledWith("list");
    expect(screen.queryByRole("button", { name: "海报" })).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "包含子片单内容" }));
    expect(onIncludeDescendants).toHaveBeenCalledWith(true);
  });

  it("sorts through the shared SortMenu", () => {
    const onSort = vi.fn();
    render(<CollectionPageHeader {...props} onSort={onSort} />);
    fireEvent.click(screen.getByRole("button", { name: "片单排序" }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "名称（升序）" }));
    expect(onSort).toHaveBeenCalledWith("name", "asc");
  });
});
