import { fireEvent, render, screen } from "@testing-library/react";
import fs from "node:fs";
import path from "node:path";
import postcss from "postcss";
import { useState } from "react";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import { MenuItem } from "../../src/components";
import { DriveMenu } from "../../src/components/DriveMenu";

// UI-45 (live-check round 015): the first item always takes the focus; whether it shows the ring
// depends on how the menu was opened, not on what had the focus before.
function Host() {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  return <>
    <button type="button" onClick={(event) => setAnchor(event.currentTarget)}
      onContextMenu={(event) => { event.preventDefault(); setAnchor(event.currentTarget); }}>更多</button>
    {anchor ? <DriveMenu label="操作" anchor={anchor} onClose={() => setAnchor(null)}><MenuItem>打开</MenuItem><MenuItem>删除</MenuItem></DriveMenu> : null}
  </>;
}
const trigger = () => screen.getByRole("button", { name: "更多" });
const menu = () => screen.getByRole("menu", { name: "操作" });
const MARK = "data-opened-by";

describe("UI-45 the focus ring of a menu", () => {
  it.each(["contextmenu", "click"])("a menu opened with the pointer (%s) shows none until the first key", (type) => {
    render(<Host />);
    fireEvent.pointerDown(trigger());
    fireEvent(trigger(), new MouseEvent(type, { bubbles: true, cancelable: true }));
    expect(screen.getByRole("menuitem", { name: "打开" })).toHaveFocus();
    expect(menu()).toHaveAttribute(MARK, "pointer");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(menu()).not.toHaveAttribute(MARK);
    expect(screen.getByRole("menuitem", { name: "删除" })).toHaveFocus();
  });

  it.each(["Enter", "ContextMenu"])("a menu opened with the keyboard (%s) shows it at once", (key) => {
    render(<Host />);
    fireEvent.pointerDown(document.body);
    fireEvent.keyDown(trigger(), { key });
    fireEvent(trigger(), new MouseEvent(key === "Enter" ? "click" : "contextmenu", { bubbles: true, cancelable: true }));
    expect(screen.getByRole("menuitem", { name: "打开" })).toHaveFocus();
    expect(menu()).not.toHaveAttribute(MARK);
  });
});

it("Q6 a menu without an entry that can run takes the focus itself, so the keys reach it", () => {
  const anchor = document.body.appendChild(document.createElement("button"));
  onTestFinished(() => anchor.remove());
  const onClose = vi.fn();
  const view = (disabled: boolean) => <DriveMenu label="操作" anchor={anchor} onClose={onClose}>
    <MenuItem disabled={disabled}>刷新</MenuItem><MenuItem disabled={disabled}>新建文件夹</MenuItem><MenuItem disabled={disabled}>全选</MenuItem>
  </DriveMenu>;
  const { rerender } = render(view(true));
  expect(menu()).toHaveFocus();
  fireEvent.keyDown(menu(), { key: "ArrowDown" });
  expect(menu()).toHaveFocus();
  // The entries can run after all: the arrows go in from the menu itself.
  rerender(view(false));
  fireEvent.keyDown(menu(), { key: "ArrowUp" });
  expect(screen.getByRole("menuitem", { name: "全选" })).toHaveFocus();
  rerender(view(true));
  menu().focus();
  fireEvent.keyDown(menu(), { key: "Escape" });
  expect(onClose).toHaveBeenCalledOnce();
});

it("F1 the search field of a menu without entries keeps the focus", () => {
  const anchor = document.body.appendChild(document.createElement("button"));
  onTestFinished(() => anchor.remove());
  render(<DriveMenu label="操作" anchor={anchor} onClose={vi.fn()}><input autoFocus aria-label="搜索演员" /></DriveMenu>);
  expect(screen.getByRole("textbox", { name: "搜索演员" })).toHaveFocus();
});

it("G1 the search field of a menu with entries has the focus, and arrow down goes to the first entry", () => {
  const anchors = [0, 1].map(() => document.body.appendChild(document.createElement("button")));
  onTestFinished(() => anchors.forEach((anchor) => anchor.remove()));
  const view = (anchor: HTMLElement) => <DriveMenu label="操作" anchor={anchor} onClose={vi.fn()}>
    <input autoFocus aria-label="搜索演员" /><MenuItem>演员甲</MenuItem><MenuItem>演员乙</MenuItem>
  </DriveMenu>;
  const { rerender } = render(view(anchors[0]!));
  const field = screen.getByRole("textbox", { name: "搜索演员" });
  expect(field).toHaveFocus();
  fireEvent.keyDown(field, { key: "ArrowDown" });
  expect(screen.getByRole("menuitem", { name: "演员甲" })).toHaveFocus();
  // From 演员 to 系列 the same menu opens at another button; its field was there before.
  anchors[1]!.focus();
  rerender(view(anchors[1]!));
  expect(field).toHaveFocus();
});

it("RCM-2 an entry that cannot run looks like a disabled button in every shared menu, also under the pointer", () => {
  const css = postcss.parse(fs.readFileSync(path.resolve(import.meta.dirname, "../../src/components/styles/components/menu.css"), "utf8"));
  const rules: { selector: string; index: number; look: Record<string, string> }[] = [];
  css.walkRules((rule) => {
    for (const selector of rule.selectors) rules.push({ selector, index: rules.length, look: Object.fromEntries(rule.nodes.flatMap((node) => (node.type === "decl" ? [[node.prop, node.value]] : []))) });
  });
  const disabled = rules.find((rule) => rule.selector === ".mp-drive-menu button:disabled");
  expect(disabled?.look).toMatchObject({ opacity: "0.48", cursor: "not-allowed", background: "transparent" });
  for (const hover of rules.filter((rule) => rule.selector === ".mp-drive-menu button:hover")) expect(disabled!.index).toBeGreaterThan(hover.index);
});
