// @vitest-environment jsdom
import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LibraryHeader } from "../../src/features/library/components/LibraryHeader";

const props = {
  meta: "40 部作品",
  segment: "works" as const,
  onSegment: vi.fn(),
  onManage: vi.fn(),
  manageExpanded: false,
};

// The scrape-all control collapses below 1120 px (CONS-R9); pin a wide viewport.
const originalWidth = window.innerWidth;
function setWidth(width: number) {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
}
afterEach(() => setWidth(originalWidth));

describe("LibraryHeader (LIB-B28 / LIB2-6)", () => {
  it("lib_b28_import_left_the_header_for_the_toolbar_action", () => {
    // LIB2-6/R-LIB6: 导入… is the shared toolbar action (LibraryImportAction),
    // never a header pill, in every segment.
    setWidth(1440);
    const { rerender } = render(<LibraryHeader {...props} />);
    expect(screen.queryByRole("button", { name: "导入…" })).toBeNull();
    rerender(<LibraryHeader {...props} segment="collections" />);
    expect(screen.queryByRole("button", { name: "导入…" })).toBeNull();
    expect(screen.getByRole("heading", { name: "影库", level: 1 })).toBeTruthy();
  });

  it("uses the shared title row for title, meta, tools, segments and selection", () => {
    setWidth(1440);
    render(<LibraryHeader {...props} onScrapeAll={vi.fn()} progress={<span>刮削中 0/2</span>} selection={<span>已选 2 部</span>} />);
    expect(screen.getByRole("heading", { name: "影库", level: 1 })).toBeTruthy();
    expect(screen.getByText("40 部作品")).toBeTruthy();
    const scrapeAll = screen.getByRole("button", { name: "刮削全部未刮削" });
    expect(scrapeAll.className).toContain("mp-btn--secondary");
    expect(scrapeAll.className).toContain("mp-btn--sm");
    expect(scrapeAll.className).not.toContain("mp-header-action");
    expect(screen.getByText("刮削中 0/2")).toBeTruthy();
    expect(screen.getByRole("button", { name: "管理影库文件夹" }).className).toContain("mp-icon-button--sm");
    expect(screen.getByText("已选 2 部")).toBeTruthy();
    // The segment control is the header's controls slot.
    expect(screen.getByRole("button", { name: "片单" })).toBeTruthy();
  });

  it("omits the count when the segment has none and skips scrape-all when not offered", () => {
    setWidth(1440);
    render(<LibraryHeader {...props} meta={undefined} />);
    expect(screen.queryByText(/部作品/)).toBeNull();
    expect(screen.queryByRole("button", { name: "刮削全部未刮削" })).toBeNull();
  });
});
