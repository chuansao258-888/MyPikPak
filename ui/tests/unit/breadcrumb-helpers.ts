import { vi } from "vitest";

/** jsdom has no layout: gives the breadcrumb row and the whole path a width, and reports later resizes. */
export function breadcrumbWidths(widths: { row: number; path: number }) {
  const observers = new Set<() => void>();
  vi.stubGlobal("ResizeObserver", class {
    constructor(private readonly changed: () => void) {}
    observe(target: Element) { if (target.classList.contains("mp-breadcrumb-row")) observers.add(this.changed); }
    unobserve() {}
    disconnect() { observers.delete(this.changed); }
  });
  const clientWidth = vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(function (this: Element) {
    return this.classList.contains("mp-breadcrumb-row") ? widths.row : 0;
  });
  const original = Element.prototype.getBoundingClientRect;
  const rect = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return this.classList.contains("mp-crumb-measure") ? new DOMRect(0, 0, widths.path, 20) : original.call(this);
  });
  return {
    resizeRow(row: number) { widths.row = row; observers.forEach((changed) => changed()); },
    restore() { clientWidth.mockRestore(); rect.mockRestore(); vi.unstubAllGlobals(); },
  };
}
