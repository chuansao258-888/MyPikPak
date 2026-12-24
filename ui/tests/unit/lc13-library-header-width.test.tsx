import { act, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { LibraryHeader } from "../../src/features/library/components/LibraryHeader";

it("LC-13 switches rails at the measured full layout width while the viewport stays at 1426", () => {
  let rowWidth = 1040;
  let measure!: () => void;
  vi.stubGlobal("innerWidth", 1426);
  vi.stubGlobal("ResizeObserver", class {
    constructor(callback: () => void) { measure = callback; }
    observe() {}
    disconnect() {}
  });
  const geometry = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this.matches(".mp-content-title-row")) return new DOMRect(0, 0, rowWidth, 36);
    if (this.matches(".mp-segmented")) return new DOMRect(0, 0, 525, 36);
    return new DOMRect();
  });
  const scrollWidth = vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(34);
  const style = document.head.appendChild(document.createElement("style"));
  style.textContent = `
    .mp-lib-header-tools {
      --mp-lib-wide-progress: 160px;
      --mp-lib-wide-scrape: 124px;
      --mp-lib-menu: 32px;
      --mp-lib-wide-selection: 140px;
      column-gap: 8px;
    }
    .mp-content-title-row, .mp-content-title-group, .mp-page-header-trailing { column-gap: 12px; }
  `;

  try {
    render(<LibraryHeader segment="works" onSegment={vi.fn()} onManage={vi.fn()} manageExpanded={false}
      onScrapeAll={vi.fn()} progress={(compact: boolean) => <span>{compact ? "compact progress" : "full progress"}</span>} />);
    const scrape = () => screen.getByRole("button", { name: "刮削全部未刮削" });
    expect(scrape()).toHaveClass("mp-icon-button");
    expect(screen.getByText("compact progress")).toBeVisible();

    rowWidth = 1067;
    act(measure);
    expect(scrape()).toHaveClass("mp-btn--secondary");
    expect(screen.getByText("full progress")).toBeVisible();

    rowWidth -= 1;
    act(measure);
    expect(scrape()).toHaveClass("mp-icon-button");
  } finally {
    geometry.mockRestore();
    scrollWidth.mockRestore();
    vi.unstubAllGlobals();
    style.remove();
  }
});

