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
