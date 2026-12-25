// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FileList, type CollectionEntry, type FileListLabels } from "../../src/components";
import { SearchOverlay, SearchToolbarField } from "../../src/features/search";

afterEach(cleanup);

const labels: FileListLabels = {
  collectionAriaLabel: "文件列表",
  colName: "名称",
  colSize: "大小",
  colModified: "修改时间",
  folderKindLabel: "文件夹",
  starredLabel: "已加星标",
};

function items(count: number): CollectionEntry[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `item-${index}`,
    name: `项目 ${index}.mp4`,
    kind: "file" as const,
    category: "video" as const,
    sizeLabel: "12 MB",
    modifiedLabel: "2026-12-25",
    starred: false,
  }));
}

function renderList(viewMode: "list" | "grid", withActions = false) {
  const onSelect = vi.fn();
  const onOpen = vi.fn();
  render(
    <FileList
      items={items(4)}
      selectedIds={[]}
      viewMode={viewMode}
      labels={labels}
      onSelect={onSelect}
      onOpen={onOpen}
      rowActions={withActions ? (entry) => <button type="button">操作 {entry.name}</button> : undefined}
    />,
  );
  return { onSelect, onOpen, options: () => screen.getAllByRole("option") };
}

describe("UI-36(c) one Tab stop per file list with arrow keys inside", () => {
  for (const viewMode of ["list", "grid"] as const) {
    it(`${viewMode}: exactly one option is in the tab order and arrows move it`, async () => {
      const { options } = renderList(viewMode);
      await waitFor(() => expect(options().length).toBeGreaterThan(1));
      const all = options();
      expect(all.filter((option) => option.getAttribute("tabindex") === "0")).toHaveLength(1);
      expect(all[0]).toHaveAttribute("tabindex", "0");
      all[0]!.focus();
      fireEvent.keyDown(all[0]!, { key: "ArrowDown" });
      await waitFor(() => expect(all[1]).toHaveFocus());
      expect(all[1]).toHaveAttribute("tabindex", "0");
      expect(all[0]).toHaveAttribute("tabindex", "-1");
    });
  }

  it("reaches the row's own buttons with Tab only on the active row", async () => {
    const { options } = renderList("list", true);
    await waitFor(() => expect(options().length).toBeGreaterThan(1));
    const all = options();
    all[0]!.focus();
    fireEvent.keyDown(all[0]!, { key: "ArrowDown" });
    await waitFor(() => expect(all[1]).toHaveFocus());
    const actionOf = (option: HTMLElement) => Array.from(option.querySelectorAll("button"))
      .filter((button) => button.textContent?.startsWith("操作"))[0]!;
    expect(actionOf(all[1]!)).toHaveAttribute("tabindex", "0");
    expect(actionOf(all[0]!)).toHaveAttribute("tabindex", "-1");
    expect(all[1]!.querySelector(".mp-select-circle")).toHaveAttribute("tabindex", "0");
    expect(all[0]!.querySelector(".mp-select-circle")).toHaveAttribute("tabindex", "-1");
  });
});

function makeAnchor() {
  const wrapper = document.createElement("div");
  const input = document.createElement("input");
  wrapper.append(input);
  wrapper.getBoundingClientRect = () => ({
    x: 0, y: 64, left: 298, top: 64, right: 698, bottom: 128, width: 400, height: 64, toJSON: () => ({}),
  });
  document.body.append(wrapper);
  return { wrapper, input };
}

describe("UI-36(a)(b) search overlay focus and arrows", () => {
  it("closes when focus leaves both the field and the panel", async () => {
    const { wrapper, input } = makeAnchor();
    const outside = document.createElement("button");
    document.body.append(outside);
    const onClose = vi.fn();
    render(
      <SearchOverlay anchor={wrapper} history={["海边"]} supportedFilters={[]} activeFilter={null}
        onFilterChange={vi.fn()} onSubmit={vi.fn()} onRemoveHistory={vi.fn()} onClearHistory={vi.fn()}
        onClose={onClose} />,
    );
    input.focus();
    screen.getByRole("button", { name: "海边" }).focus();
    expect(onClose).not.toHaveBeenCalled();
    outside.focus();
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("ArrowDown in the field asks for the history rows and ArrowUp from the first row returns to the field", () => {
    const onArrowDown = vi.fn();
    render(
      <SearchToolbarField value="" active onChange={vi.fn()} onActivate={vi.fn()} onArrowDown={onArrowDown}
        onSubmit={vi.fn()} onClear={vi.fn()} onEscape={vi.fn()} />,
    );
    fireEvent.keyDown(screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" }), { key: "ArrowDown" });
    expect(onArrowDown).toHaveBeenCalledTimes(1);

    const { wrapper, input } = makeAnchor();
    render(
      <SearchOverlay anchor={wrapper} history={["海边", "夜空"]} supportedFilters={[]} activeFilter={null}
        onFilterChange={vi.fn()} onSubmit={vi.fn()} onRemoveHistory={vi.fn()} onClearHistory={vi.fn()}
        onClose={vi.fn()} />,
    );
    const first = screen.getByRole("button", { name: "海边" });
    first.focus();
    fireEvent.keyDown(first, { key: "ArrowUp" });
    expect(input).toHaveFocus();
  });
});
