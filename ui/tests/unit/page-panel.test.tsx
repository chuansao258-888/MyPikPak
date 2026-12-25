import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { KeepAliveActiveContext, MenuItem } from "../../src/components";
import { DriveMenu } from "../../src/components/DriveMenu";
import { newFolderCommand, refreshCommand, selectAllCommand, usePagePanel } from "../../src/components/page";
import { useReloadGuard } from "../../src/components/shortcuts";

const calls = { refresh: vi.fn(), create: vi.fn(), remove: vi.fn(), rename: vi.fn(), back: vi.fn() };
const ids = ["a", "b", "c"];

function PanelPage({ initial = [], busy = false, loading = false }: { initial?: string[]; busy?: boolean; loading?: boolean }) {
  const page = useRef<HTMLDivElement>(null);
  const [selected, setSelected] = useState<string[]>(initial);
  const [row, setRow] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  const menu = usePagePanel({
    page, menuLabel: "页面操作",
    commands: [
      newFolderCommand({ label: "新建文件夹", onSelect: calls.create }),
      refreshCommand({ label: "刷新", disabled: busy, onSelect: calls.refresh }),
      selectAllCommand({ ids, selectedIds: selected, onChange: setSelected, disabled: loading, label: (all) => (all ? "取消全选" : "全选") }),
    ],
    selection: { count: selected.length, onDelete: calls.remove, onRename: calls.rename },
    onBack: calls.back,
  });
  return (
    <div className="mp-main-col">
      <header data-testid="toolbar">工具栏</header>
      <div ref={page} data-testid="page">
        <h1 tabIndex={-1}>标题</h1>
        <button type="button">页面按钮</button>
        <input aria-label="筛选" defaultValue="文字" />
        <output aria-label="已选">{selected.join(",")}</output>
        <div role="listbox" aria-label="列表">
          {ids.map((id, index) => (
            <div key={id} role="option" aria-selected={selected.includes(id)} tabIndex={index === 1 ? 0 : -1}
              onContextMenu={(event) => { event.preventDefault(); setRow({ anchor: event.currentTarget, x: event.clientX, y: event.clientY }); }}>行 {id}</div>
          ))}
        </div>
        {menu}
        {row ? <DriveMenu className="mp-context-menu" label="条目操作" anchor={row.anchor} point={{ x: row.x, y: row.y }} onClose={() => setRow(null)}><MenuItem>打开</MenuItem></DriveMenu> : null}
      </div>
      <div className="mp-selection-bar" data-testid="bar">选择栏</div>
    </div>
  );
}

const rightClick = (target: Element) => {
  fireEvent.pointerDown(target, { button: 2, clientX: 20, clientY: 20 });
  return fireEvent.contextMenu(target, { button: 2, clientX: 20, clientY: 20 });
};
const pageMenu = () => screen.queryByRole("menu", { name: "页面操作" });
const selected = () => screen.getByLabelText("已选").textContent;
const press = (target: Element, init: KeyboardEventInit) => fireEvent.keyDown(target, init);

beforeEach(() => Object.values(calls).forEach((fn) => fn.mockClear()));
afterEach(cleanup);

describe("LC-48 the whole panel answers the right click", () => {
  it.each(["工具栏", "标题", "页面按钮"])("RCM-1 %s opens the page menu", (text) => {
    render(<PanelPage />);
    expect(rightClick(screen.getByText(text))).toBe(false);
    const menu = pageMenu()!;
    expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["新建文件夹", "刷新", "全选"]);
  });

  it("RCM-1 the gap between the sidebar and the panel answers, the sidebar does not", () => {
    render(<div className="mp-shell-layout" data-testid="layout"><aside>侧栏</aside><PanelPage /></div>);
    rightClick(screen.getByText("侧栏"));
    expect(pageMenu()).toBeNull();
    expect(rightClick(screen.getByTestId("layout"))).toBe(false);
    expect(pageMenu()).toBeVisible();
  });

  it("RCM-1 an item opens its own menu, a text field and the selection bar keep theirs", () => {
    render(<PanelPage />);
    rightClick(screen.getByRole("option", { name: "行 a" }));
    expect(screen.getByRole("menu", { name: "条目操作" })).toBeVisible();
    expect(pageMenu()).toBeNull();
    expect(rightClick(screen.getByLabelText("筛选"))).toBe(true);
    expect(rightClick(screen.getByTestId("bar"))).toBe(true);
    expect(pageMenu()).toBeNull();
  });

  it("RCM-2 an entry that cannot run is shown disabled", () => {
    render(<PanelPage busy />);
    rightClick(screen.getByText("标题"));
    expect(screen.getByRole("menuitem", { name: "刷新" })).toBeDisabled();
    fireEvent.click(screen.getByRole("menuitem", { name: "新建文件夹" }));
    expect(calls.create).toHaveBeenCalledOnce();
    expect(pageMenu()).toBeNull();
  });

  it("RCM-3 the same right click closes the open menu and opens the right one", () => {
    render(<PanelPage />);
    rightClick(screen.getByText("标题"));
    rightClick(screen.getByRole("option", { name: "行 a" }));
    expect(screen.getAllByRole("menu").map((menu) => menu.getAttribute("aria-label"))).toEqual(["条目操作"]);
    rightClick(screen.getByText("标题"));
    expect(screen.getAllByRole("menu").map((menu) => menu.getAttribute("aria-label"))).toEqual(["页面操作"]);
  });

  it("RCM-4 the page menu leaves the selection alone", () => {
    render(<PanelPage initial={["a", "c"]} />);
    rightClick(screen.getByText("标题"));
    expect(selected()).toBe("a,c");
  });

  it("a hidden kept page has neither menu nor keys", () => {
    render(<KeepAliveActiveContext.Provider value={false}><PanelPage /></KeepAliveActiveContext.Provider>);
    rightClick(screen.getByText("标题"));
    expect(pageMenu()).toBeNull();
    press(document.body, { key: "a", ctrlKey: true });
    press(document.body, { key: "F5" });
    expect(selected()).toBe("");
    expect(calls.refresh).not.toHaveBeenCalled();
  });
});

describe("Q2 only a layer of the visible page keeps the keys", () => {
  it.each([{ inert: true }, { "aria-hidden": true }])("a layer inside a hidden kept page (%j) blocks nothing", (hidden) => {
    render(<><div {...hidden}><aside className="mp-scrape-panel">获取预览</aside></div><PanelPage initial={["a"]} /></>);
    press(document.body, { key: "Delete" });
    press(document.body, { key: "F5" });
    press(document.body, { key: "Backspace" });
    press(document.body, { key: "a", ctrlKey: true });
    expect(calls.remove).toHaveBeenCalledOnce();
    expect(calls.refresh).toHaveBeenCalledOnce();
    expect(calls.back).toHaveBeenCalledOnce();
    expect(selected()).toBe("a,b,c");
  });

  it("the same layer on the visible page still does", () => {
    render(<><aside className="mp-scrape-panel">获取预览</aside><PanelPage initial={["a"]} /></>);
    press(document.body, { key: "Delete" });
    press(document.body, { key: "F5" });
    expect(calls.remove).not.toHaveBeenCalled();
    expect(calls.refresh).not.toHaveBeenCalled();
  });
});

describe("LC-47 the keys work anywhere on the page", () => {
  it("Q8 Ctrl+A leaves the focus alone when 全选 cannot run", () => {
    render(<PanelPage loading />);
    const button = screen.getByRole("button", { name: "页面按钮" });
    button.focus();
    expect(press(button, { key: "a", ctrlKey: true })).toBe(false);
    expect(selected()).toBe("");
    expect(button).toHaveFocus();
  });

  it("KBD-1 Ctrl+A from the page selects all, moves the focus to the Tab stop of the list and marks no text", () => {
    render(<PanelPage />);
    expect(press(document.body, { key: "a", ctrlKey: true })).toBe(false);
    expect(selected()).toBe("a,b,c");
    expect(screen.getByRole("option", { name: "行 b" })).toHaveFocus();
    // A second Ctrl+A never clears the selection.
    press(document.activeElement!, { key: "a", ctrlKey: true });
    expect(selected()).toBe("a,b,c");
  });

  it("KBD-1 a text field keeps Ctrl+A, Delete, F2 and Backspace", () => {
    render(<PanelPage initial={["a"]} />);
    const field = screen.getByLabelText("筛选");
    for (const init of [{ key: "a", ctrlKey: true }, { key: "Delete" }, { key: "F2" }, { key: "Backspace" }]) {
      expect(press(field, init), init.key).toBe(true);
    }
    expect(selected()).toBe("a");
    expect(calls.remove).not.toHaveBeenCalled();
    expect(calls.rename).not.toHaveBeenCalled();
    expect(calls.back).not.toHaveBeenCalled();
  });

  it("KBD-1 Delete and F2 without a selection do nothing", () => {
    render(<PanelPage />);
    press(document.body, { key: "Delete" });
    press(document.body, { key: "F2" });
    expect(calls.remove).not.toHaveBeenCalled();
    expect(calls.rename).not.toHaveBeenCalled();
    cleanup();
    render(<PanelPage initial={["a"]} />);
    press(document.body, { key: "Delete" });
    press(document.body, { key: "F2" });
    expect(calls.remove).toHaveBeenCalledOnce();
    expect(calls.rename).toHaveBeenCalledOnce();
  });

  it("KBD-1 an open menu keeps the keys, a held key runs nothing", () => {
    render(<PanelPage initial={["a"]} />);
    press(document.body, { key: "Delete", repeat: true });
    rightClick(screen.getByText("标题"));
    press(document.activeElement!, { key: "Delete" });
    press(document.activeElement!, { key: "F5" });
    expect(calls.remove).not.toHaveBeenCalled();
    expect(calls.refresh).not.toHaveBeenCalled();
  });

  it("KBD-4 F5, Ctrl+R, Backspace, Alt+← and Ctrl+Shift+N run the page's own actions and never the web view's", () => {
    render(<PanelPage />);
    for (const init of [{ key: "F5" }, { key: "r", ctrlKey: true }]) expect(press(document.body, init), init.key).toBe(false);
    expect(calls.refresh).toHaveBeenCalledTimes(2);
    for (const init of [{ key: "Backspace" }, { key: "ArrowLeft", altKey: true }]) expect(press(document.body, init), init.key).toBe(false);
    expect(calls.back).toHaveBeenCalledTimes(2);
    expect(press(document.body, { key: "N", ctrlKey: true, shiftKey: true })).toBe(false);
    expect(calls.create).toHaveBeenCalledOnce();
  });

  it("KBD-4 F5 in a text field refreshes the page too", () => {
    render(<PanelPage />);
    expect(press(screen.getByLabelText("筛选"), { key: "F5" })).toBe(false);
    expect(calls.refresh).toHaveBeenCalledOnce();
  });

  it("KBD-4 a disabled 刷新 and a window without a page still never reload the web view", () => {
    const Guarded = ({ page }: { page: boolean }) => { useReloadGuard(); return page ? <PanelPage busy /> : <input aria-label="登录" />; };
    const { rerender } = render(<Guarded page />);
    expect(press(document.body, { key: "F5" })).toBe(false);
    expect(calls.refresh).not.toHaveBeenCalled();
    rerender(<Guarded page={false} />);
    for (const init of [{ key: "F5" }, { key: "r", ctrlKey: true }, { key: "R", ctrlKey: true, shiftKey: true }, { key: "F5", ctrlKey: true }]) {
      expect(press(screen.getByLabelText("登录"), init), init.key).toBe(false);
    }
  });
});
