// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { LibraryHeader } from "../../src/features/library/components/LibraryHeader";
import { LibraryImportAction } from "../../src/features/library/components/LibraryImportAction";

afterEach(cleanup);

function withViewportWidth(width: number, run: () => void) {
  const original = window.innerWidth;
  Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: width });
  try {
    run();
  } finally {
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: original });
  }
}

describe("H0 lane H-D header actions", () => {
  it("h0_n1_scrape_all_icon_is_not_search", () => {
    withViewportWidth(980, () => {
      render(<LibraryHeader
        segment="works"
        onSegment={() => {}}
        onManage={() => {}}
        manageExpanded={false}
        onScrapeAll={() => {}}
      />);
      // N1: the compact 刮削全部未刮削 entry fetches metadata — it must not read as
      // a search (magnifying glass) nor reuse the progress chip's refresh glyph.
      const button = screen.getByRole("button", { name: "刮削全部未刮削" });
      const icon = button.querySelector("svg");
      expect(icon?.getAttribute("data-icon")).toBe("sparkle");
      expect(button.getAttribute("title")).toBe("刮削全部未刮削");
    });
  });

  it("h0_n2_import_action_has_plus_icon", () => {
    const host = document.createElement("div");
    document.body.append(host);
    try {
      const view = render(<LibraryImportAction host={host} active onImport={() => {}} />);
      const button = screen.getByRole("button", { name: "导入影库文件夹…" });
      // N2: same control as Files' 新建文件夹 — secondary toolbar action + plus.
      expect(button.className).toContain("mp-btn--secondary");
      expect(button.className).toContain("mp-toolbar-action");
      expect(button.className).toContain("mp-library-import-action");
      expect(button.querySelector("svg")?.getAttribute("data-icon")).toBe("plus");
      expect(button.textContent).toBe("导入影库文件夹…");
      view.unmount();
    } finally {
      host.remove();
    }
  });
});
