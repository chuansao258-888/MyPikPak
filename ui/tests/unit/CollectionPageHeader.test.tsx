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
