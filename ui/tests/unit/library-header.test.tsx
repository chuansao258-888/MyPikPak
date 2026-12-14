// @vitest-environment jsdom
import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { LibraryHeader } from "../../src/features/library/components/LibraryHeader";

const props = {
  total: 40,
  hasRoots: true,
  segment: "works" as const,
  onSegment: vi.fn(),
  onImport: vi.fn(),
  onManage: vi.fn(),
  manageExpanded: false,
};

describe("LibraryHeader (LIB-B28)", () => {
  it("lib_b28_import_hidden_in_collections_segment", () => {
    const { rerender } = render(<LibraryHeader {...props} />);
    expect(screen.getByRole("button", { name: "导入…" })).toBeTruthy();
    rerender(<LibraryHeader {...props} segment="collections" />);
    expect(screen.queryByRole("button", { name: "导入…" })).toBeNull();
    expect(screen.getByRole("heading", { name: "影库", level: 1 })).toBeTruthy();
  });

  it("uses the shared title row for title, meta, tools, segments and selection", () => {
    render(<LibraryHeader {...props} onScrapeAll={vi.fn()} selection={<span>已选 2 部</span>} />);
    expect(screen.getByRole("heading", { name: "影库", level: 1 })).toBeTruthy();
    expect(screen.getByText("40 部作品")).toBeTruthy();
    expect(screen.getByRole("button", { name: "导入…" }).className).toContain("mp-header-action");
    expect(screen.getByRole("button", { name: "刮削全部未刮削" }).className).toContain("mp-header-action");
    expect(screen.getByRole("button", { name: "管理影库文件夹" }).className).toContain("mp-icon-button--sm");
    expect(screen.getByText("已选 2 部")).toBeTruthy();
    // The segment control is the header's controls slot.
    expect(screen.getByRole("button", { name: "片单" })).toBeTruthy();
  });

  it("omits the count when there are no roots and skips scrape-all when not offered", () => {
    render(<LibraryHeader {...props} hasRoots={false} />);
    expect(screen.queryByText(/部作品/)).toBeNull();
    expect(screen.queryByRole("button", { name: "刮削全部未刮削" })).toBeNull();
  });
});
