import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ComponentProps } from "react";
import { SearchOverlay, SearchToolbarField } from "../../src/features/search";
import { useSearchWorkspace } from "../../src/features/search/hooks/useSearchWorkspace";

function makeAnchor(): HTMLElement {
  const element = document.createElement("div");
  element.getBoundingClientRect = () => ({
    x: 0, y: 64, left: 298, top: 64, right: 698, bottom: 128, width: 400, height: 64, toJSON: () => ({}),
  });
  document.body.append(element);
  return element;
}

function overlay(props: Partial<ComponentProps<typeof SearchOverlay>> = {}) {
  const base = {
    anchor: makeAnchor(),
    history: ["海边", "夜空"],
    supportedFilters: ["starred", "audio", "image", "video", "folder"] as never[],
    activeFilter: null,
    onFilterChange: vi.fn(),
    onSubmit: vi.fn(),
    onRemoveHistory: vi.fn(),
    onClearHistory: vi.fn(),
    onClose: vi.fn(),
  };
  render(<SearchOverlay {...base} {...props} />);
  return base;
}

describe("search toolbar field and in-place overlay (M7-D03, M7-AC-06)", () => {
  it("does not submit while an IME composition is active and submits on plain Enter", () => {
    const onSubmit = vi.fn();
    render(
      <SearchToolbarField value="海边" active={false} onChange={vi.fn()} onActivate={vi.fn()}
        onSubmit={onSubmit} onClear={vi.fn()} onEscape={vi.fn()} />,
    );
    const input = screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    fireEvent.keyDown(input, { key: "Enter", isComposing: true });
    expect(onSubmit).not.toHaveBeenCalled();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onSubmit).toHaveBeenCalledWith("海边");
  });

  it("SRC-B13 the clear button clears without opening a closed overlay", () => {
    const onActivate = vi.fn();
    const onClear = vi.fn();
    render(
      <SearchToolbarField value="海边" active={false} onChange={vi.fn()} onActivate={onActivate}
        onSubmit={vi.fn()} onClear={onClear} onEscape={vi.fn()} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "清空搜索词" }));
    expect(onClear).toHaveBeenCalledTimes(1);
    expect(onActivate).not.toHaveBeenCalled();
    expect(screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" })).not.toHaveFocus();
  });

  it("SRC-B13 the clear button keeps focus in an already open overlay", () => {
    const onActivate = vi.fn();
    render(
      <SearchToolbarField value="海边" active onChange={vi.fn()} onActivate={onActivate}
        onSubmit={vi.fn()} onClear={vi.fn()} onEscape={vi.fn()} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "清空搜索词" }));
    expect(screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" })).toHaveFocus();
  });

  it("Esc closes the overlay without bubbling to the underlying page", () => {
    const onEscape = vi.fn();
    const pageHandler = vi.fn();
    render(
      <div onKeyDown={pageHandler}>
        <SearchToolbarField value="" active onChange={vi.fn()} onActivate={vi.fn()}
          onSubmit={vi.fn()} onClear={vi.fn()} onEscape={onEscape} />
      </div>,
    );
    fireEvent.keyDown(screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" }), { key: "Escape" });
    expect(onEscape).toHaveBeenCalledTimes(1);
    expect(pageHandler).not.toHaveBeenCalled();
  });

  it("renders only supported chips, exclusive toggling", () => {
    const { onFilterChange } = overlay();
    const group = screen.getByRole("group", { name: "按类型或状态筛选" });
    const buttons = Array.from(group.querySelectorAll("button"));
    // shared/uploaded are dropped when the current source does not support them.
    expect(buttons.map((button) => button.textContent)).toEqual(["已加星标", "音乐", "图片", "视频", "文件夹"]);
    fireEvent.click(buttons[0]!);
    fireEvent.click(buttons[1]!);
    expect(onFilterChange.mock.calls.map(([filter]) => filter)).toEqual(["starred", "audio"]);
  });

  it("history rows submit on click and remove individually", () => {
    const { onSubmit, onRemoveHistory } = overlay();
    fireEvent.click(screen.getByRole("button", { name: "海边" }));
    expect(onSubmit).toHaveBeenCalledWith("海边");
    fireEvent.click(screen.getByRole("button", { name: "移除 夜空" }));
    expect(onRemoveHistory).toHaveBeenCalledWith("夜空");
  });

  it("clearing history requires a second explicit confirmation", async () => {
    const { onClearHistory } = overlay();
    fireEvent.click(screen.getByRole("button", { name: "清空" }));
    expect(onClearHistory).not.toHaveBeenCalled();
    expect(screen.getByText("确认清空本机搜索历史？")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(screen.queryByText("确认清空本机搜索历史？")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "清空" }));
    fireEvent.click(screen.getByRole("button", { name: "清空" }));
    await waitFor(() => expect(onClearHistory).toHaveBeenCalledTimes(1));
  });

  it("share-code footer is absent without the share entry and routes through the overlay when present", () => {
    const withoutEntry = render(<SearchOverlay anchor={makeAnchor()} history={[]} supportedFilters={[]}
      activeFilter={null} onFilterChange={vi.fn()} onSubmit={vi.fn()} onRemoveHistory={vi.fn()}
      onClearHistory={vi.fn()} onClose={vi.fn()} />);
    expect(screen.queryByText("查看分享码")).not.toBeInTheDocument();
    withoutEntry.unmount();
    const onOpenShareCode = vi.fn();
    overlay({ onOpenShareCode });
    const subtitle = screen.getByText("不会把文件搜索词发送给分享服务");
    expect(screen.getByText("查看分享码")).toBeInTheDocument();
    fireEvent.click(subtitle.closest("button")!);
    expect(onOpenShareCode).toHaveBeenCalledTimes(1);
  });

  it("clearing search returns to All Files root from both search results and a folder opened from search", () => {
    const onNavigate = vi.fn();
    const onClearSearch = vi.fn();
    const { result, rerender } = renderHook(
      ({ activePage }: { activePage: string }) => useSearchWorkspace({
        activePage,
        onNavigate,
        onClearSearch,
        onOpenFolder: vi.fn(),
        sessionId: "s1",
      }),
      { initialProps: { activePage: "files" } },
    );

    // Unsubmitted draft on another page: clear only resets the draft.
    rerender({ activePage: "collections" });
    act(() => result.current.setSearchDraft("draft"));
    act(() => result.current.clearSearchDraft());
    expect(result.current.searchDraft).toBe("");
    expect(onClearSearch).not.toHaveBeenCalled();

    // Submitted search: clearing from search results triggers onClearSearch.
    act(() => result.current.submitSearch("海边", null));
    rerender({ activePage: "search" });
    act(() => result.current.clearSearchDraft());
    expect(onClearSearch).toHaveBeenCalledTimes(1);

    // Opened a folder from search results (activePage is now "files", searchQuery still set):
    // clearing still triggers onClearSearch so Files resets back to root.
    act(() => result.current.submitSearch("旅行", null));
    rerender({ activePage: "files" });
    act(() => result.current.clearSearchDraft());
    expect(onClearSearch).toHaveBeenCalledTimes(2);
    expect(result.current.searchQuery).toBeNull();
  });
});
