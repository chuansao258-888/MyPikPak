import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { CollectionEntry } from "../../src/components";

const iconRenderCounter = vi.hoisted(() => ({ count: 0 }));

vi.mock("../../src/components/Icon", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../src/components/Icon")>();
  return {
    ...actual,
    Icon: (props: Parameters<typeof actual.Icon>[0]) => {
      iconRenderCounter.count += 1;
      return actual.Icon(props);
    },
  };
});

import { FileList, type FileListLabels } from "../../src/components";

const labels: FileListLabels = {
  collectionAriaLabel: "文件列表",
  colName: "名称",
  colSize: "大小",
  colModified: "修改时间",
  folderKindLabel: "文件夹",
  starredLabel: "已加星标",
};

function makeItems(count: number): CollectionEntry[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `item-${index}`,
    name: `Item ${index}`,
    kind: index % 5 === 0 ? "folder" : "file",
    category: index % 5 === 0 ? "folder" : "video",
    sizeLabel: index % 5 === 0 ? "—" : "12 MB",
    modifiedLabel: "2026-11-24",
    starred: false,
  }));
}

describe("PERF-R1 FileList virtualization & memoization", () => {
  it("fades first content as one block, only mounted inserts, and skips motion when reduced", () => {
    document.querySelectorAll('.mp-row-exit[aria-hidden="true"]').forEach((ghost) => ghost.remove());
    const animate = vi.fn((_frames?: Keyframe[] | PropertyIndexedKeyframes, _options?: number | KeyframeAnimationOptions) =>
      ({ cancel: vi.fn() } as unknown as Animation));
    Object.defineProperty(HTMLElement.prototype, "animate", { configurable: true, writable: true, value: animate });
    const originalGetBoundingClientRect = HTMLElement.prototype.getBoundingClientRect;
    Object.defineProperty(HTMLElement.prototype, "getBoundingClientRect", {
      configurable: true,
      writable: true,
      value: function getBoundingClientRect(this: HTMLElement) {
        return this.matches(".mp-file-card")
          ? new DOMRect(100, 120, 200, 192)
          : originalGetBoundingClientRect.call(this);
      },
    });
    const items = makeItems(3);
    const props = { selectedIds: [] as string[], viewMode: "grid" as const, labels,
      onSelect: vi.fn(), onOpen: vi.fn() };
    const { rerender } = render(<FileList {...props} items={items.slice(0, 2)} />);
    expect(animate.mock.calls.some((call) => (call[1] as KeyframeAnimationOptions)?.duration === 140)).toBe(true);
    animate.mockClear();
    rerender(<FileList {...props} items={items} />);
    expect(animate.mock.calls.some((call) => (call[1] as KeyframeAnimationOptions)?.duration === 120)).toBe(true);
    animate.mockClear();
    rerender(<FileList {...props} items={items.slice(0, 2)} />);
    expect(document.body.querySelector('[aria-hidden="true"]')).not.toBeNull();
    expect(document.body.querySelector('.mp-row-exit[aria-hidden="true"][data-entry-id="item-2"]')).not.toBeNull();
    document.documentElement.dataset.reducedMotion = "true";
    animate.mockClear();
    rerender(<FileList {...props} items={[...items, ...makeItems(1).map((item) => ({ ...item, id: "reduced-new" }))]} />);
    expect(animate).not.toHaveBeenCalled();
    delete document.documentElement.dataset.reducedMotion;
    Object.defineProperty(HTMLElement.prototype, "getBoundingClientRect", { configurable: true, writable: true, value: originalGetBoundingClientRect });
  });

  it("does not create an exit clone from a collapsed zero-size card measurement", () => {
    document.querySelectorAll('.mp-row-exit[aria-hidden="true"]').forEach((ghost) => ghost.remove());
    const items = makeItems(2);
    const props = { selectedIds: [] as string[], viewMode: "grid" as const, labels,
      onSelect: vi.fn(), onOpen: vi.fn() };
    const { rerender } = render(<FileList {...props} items={items} />);
    rerender(<FileList {...props} items={items.slice(0, 1)} />);
    expect(document.body.querySelector('.mp-row-exit[aria-hidden="true"][data-entry-id="item-1"]')).toBeNull();
  });

  it("preserves scroll position across a diff update", () => {
    const scroll = document.createElement("div");
    scroll.className = "mp-content-scroll";
    document.body.appendChild(scroll);
    onTestFinished(() => scroll.remove());
    const items = makeItems(40);
    const props = { selectedIds: [] as string[], viewMode: "list" as const, labels,
      onSelect: vi.fn(), onOpen: vi.fn() };
    const { rerender } = render(<FileList {...props} items={items} />, { container: scroll });
    scroll.scrollTop = 240;
    const diffed = [items[0]!, { ...items[1]!, id: "inserted-1", name: "inserted.txt" }, ...items.slice(2)];
    rerender(<FileList {...props} items={diffed} />);
    expect(scroll.scrollTop).toBe(240);
  });

  it("bounds rendered DOM cards for 10,000 items in grid and list modes with aria-setsize/posinset", () => {
    const items = makeItems(10_000);
    const { rerender } = render(
      <FileList
        items={items}
        selectedIds={[]}
        viewMode="grid"
        labels={labels}
        onSelect={vi.fn()}
        onOpen={vi.fn()}
      />,
    );

    const gridOptions = screen.getAllByRole("option");
    expect(gridOptions.length).toBeGreaterThan(0);
    expect(gridOptions.length).toBeLessThanOrEqual(200);
    expect(gridOptions[0]).toHaveAttribute("aria-setsize", "10000");
    expect(gridOptions[0]).toHaveAttribute("aria-posinset", "1");

    rerender(
      <FileList
        items={items}
        selectedIds={[]}
        viewMode="list"
        labels={labels}
        onSelect={vi.fn()}
        onOpen={vi.fn()}
      />,
    );

    const listOptions = screen.getAllByRole("option");
    expect(listOptions.length).toBeGreaterThan(0);
    expect(listOptions.length).toBeLessThanOrEqual(200);
    expect(listOptions[0]).toHaveAttribute("aria-setsize", "10000");
    expect(listOptions[0]).toHaveAttribute("aria-posinset", "1");
  });

  it("does not re-render unaffected rows/cards when selection changes", () => {
    const items = makeItems(10_000);
    const { rerender } = render(
      <FileList
        items={items}
        selectedIds={[]}
        viewMode="grid"
        labels={labels}
        onSelect={() => undefined}
        onOpen={() => undefined}
      />,
    );

    const renderedCount = screen.getAllByRole("option").length;
    expect(renderedCount).toBeGreaterThan(8);

    // Select item-1: only item-1's FileCard should re-render (2 icons per card: check + category)
    iconRenderCounter.count = 0;
    rerender(
      <FileList
        items={items}
        selectedIds={["item-1"]}
        viewMode="grid"
        labels={labels}
        onSelect={() => undefined}
        onOpen={() => undefined}
      />,
    );
    expect(iconRenderCounter.count).toBeLessThanOrEqual(3);

    // Move selection from item-1 to item-2: only 2 cards should re-render
    iconRenderCounter.count = 0;
    rerender(
      <FileList
        items={items}
        selectedIds={["item-2"]}
        viewMode="grid"
        labels={labels}
        onSelect={() => undefined}
        onOpen={() => undefined}
      />,
    );
    expect(iconRenderCounter.count).toBeLessThanOrEqual(6);

    // Verify list mode memoization as well
    rerender(
      <FileList
        items={items}
        selectedIds={[]}
        viewMode="list"
        labels={labels}
        onSelect={() => undefined}
        onOpen={() => undefined}
      />,
    );

    iconRenderCounter.count = 0;
    rerender(
      <FileList
        items={items}
        selectedIds={["item-3"]}
        viewMode="list"
        labels={labels}
        onSelect={() => undefined}
        onOpen={() => undefined}
      />,
    );
    expect(iconRenderCounter.count).toBeLessThanOrEqual(3);

    iconRenderCounter.count = 0;
    rerender(
      <FileList
        items={items}
        selectedIds={["item-4"]}
        viewMode="list"
        labels={labels}
        onSelect={() => undefined}
        onOpen={() => undefined}
      />,
    );
    expect(iconRenderCounter.count).toBeLessThanOrEqual(6);
  });

  it("moves focus to off-screen items on End and Home in a 10,000-item list", () => {
    const items = makeItems(10_000);
    render(
      <div className="mp-content-scroll">
        <FileList
          items={items}
          selectedIds={[]}
          viewMode="list"
          labels={labels}
          onSelect={vi.fn()}
          onOpen={vi.fn()}
        />
      </div>,
    );

    const first = screen.getByRole("option", { name: /Item 0/ });
    first.focus();
    fireEvent.keyDown(first, { key: "End" });

    const last = screen.getByRole("option", { name: /Item 9999/ });
    expect(last).toHaveFocus();
    expect(last).toHaveAttribute("aria-posinset", "10000");

    fireEvent.keyDown(last, { key: "Home" });
    const firstAgain = screen.getByRole("option", { name: /Item 0/ });
    expect(firstAgain).toHaveFocus();
    expect(firstAgain).toHaveAttribute("aria-posinset", "1");
  });
});
