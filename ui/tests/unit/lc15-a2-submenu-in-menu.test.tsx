// Review UI-A, A2 and B3: the 片单 submenu belongs to its menu, for the pointer and for the keyboard.
import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { CollectionRecentSubmenu, MenuItem } from "../../src/components";
import { DriveMenu } from "../../src/components/DriveMenu";

const labels = { add: "加入片单", recentAria: "最近使用的片单", choose: "选择片单…" };
const recent = [{ id: "c1", name: "片单甲" }, { id: "c2", name: "片单乙" }];

function Host({ onChoose, onChoosePicker }: { onChoose: (id: string) => void; onChoosePicker: () => void }) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const close = () => setAnchor(null);
  return <>
    <button type="button" onClick={(event) => setAnchor(event.currentTarget)}>条目</button>
    <p>页面</p>
    {anchor ? (
      <DriveMenu className="mp-context-menu" label="条目操作" anchor={anchor} onClose={(restore) => { close(); if (restore) anchor.focus(); }}>
        <MenuItem onClick={close}>打开</MenuItem>
        <CollectionRecentSubmenu labels={labels} recent={recent}
          onChoose={(id) => { onChoose(id); close(); }} onChoosePicker={() => { onChoosePicker(); close(); }} />
        <MenuItem onClick={close}>重命名</MenuItem>
      </DriveMenu>
    ) : null}
  </>;
}

function openMenu() {
  const onChoose = vi.fn();
  const onChoosePicker = vi.fn();
  render(<Host onChoose={onChoose} onChoosePicker={onChoosePicker} />);
  fireEvent.click(screen.getByRole("button", { name: "条目" }));
  return { onChoose, onChoosePicker, trigger: screen.getByRole("menuitem", { name: "加入片单" }) };
}
const item = (name: string) => screen.getByRole("menuitem", { name });
const submenu = () => screen.queryByRole("menu", { name: "最近使用的片单" });

afterEach(() => { vi.useRealTimers(); });

it.each([["片单甲", "c1"], ["选择片单…", null]])("A2 a press of 250 ms on %s chooses it", (name, id) => {
  vi.useFakeTimers();
  const { onChoose, onChoosePicker, trigger } = openMenu();
  fireEvent.mouseEnter(trigger.parentElement!);
  const entry = item(name);
  fireEvent.pointerDown(entry);
  act(() => vi.advanceTimersByTime(250));
  expect(entry).toBeInTheDocument();
  fireEvent.pointerUp(entry);
  fireEvent.click(entry);
  if (id) expect(onChoose).toHaveBeenCalledExactlyOnceWith(id);
  else expect(onChoosePicker).toHaveBeenCalledOnce();
  expect(screen.queryByRole("menu")).toBeNull();
});

it("A2 a press outside both nodes still closes the menu and the submenu", () => {
  const { trigger } = openMenu();
  fireEvent.mouseEnter(trigger.parentElement!);
  fireEvent.pointerDown(screen.getByText("页面"));
  expect(screen.queryByRole("menu")).toBeNull();
});

it.each(["{ArrowRight}", "{Enter}"])("B3 %s goes to the first entry, the arrow keys stay inside, Enter chooses", async (key) => {
  const user = userEvent.setup();
  const { onChoose, trigger } = openMenu();
  await user.keyboard("{ArrowDown}");
  expect(trigger).toHaveFocus();
  await user.keyboard(key);
  expect(item("片单甲")).toHaveFocus();
  await user.keyboard("{ArrowDown}");
  expect(item("片单乙")).toHaveFocus();
  await user.keyboard("{ArrowDown}{ArrowDown}");
  expect(item("片单甲")).toHaveFocus();
  await user.keyboard("{ArrowUp}");
  expect(item("选择片单…")).toHaveFocus();
  await user.keyboard("{Home}");
  expect(item("片单甲")).toHaveFocus();
  await user.keyboard("{End}");
  expect(item("选择片单…")).toHaveFocus();
  await user.keyboard("{Home}{ArrowDown}{Enter}");
  expect(onChoose).toHaveBeenCalledExactlyOnceWith("c2");
});

it("B3 → goes into a submenu that the pointer has opened", async () => {
  const { trigger } = openMenu();
  fireEvent.mouseEnter(trigger.parentElement!);
  trigger.focus();
  await userEvent.keyboard("{ArrowRight}");
  expect(item("片单甲")).toHaveFocus();
});

it.each(["{ArrowLeft}", "{Escape}"])("B3 %s goes back to the entry of the menu, a second Esc closes the menu", async (key) => {
  const user = userEvent.setup();
  const { trigger } = openMenu();
  await user.keyboard("{ArrowDown}{ArrowRight}");
  await user.keyboard(key);
  expect(submenu()).toBeNull();
  expect(trigger).toHaveFocus();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("menu")).toBeNull();
  expect(screen.getByRole("button", { name: "条目" })).toHaveFocus();
});

it("B3 a held Enter that opened the submenu does not choose its first entry", async () => {
  const { onChoose } = openMenu();
  await userEvent.keyboard("{ArrowDown}{Enter}");
  expect(fireEvent.keyDown(item("片单甲"), { key: "Enter", repeat: true })).toBe(false);
  expect(onChoose).not.toHaveBeenCalled();
});

it("B3 a submenu that closes behind the pointer gives the focus back to its entry", async () => {
  const { trigger } = openMenu();
  await userEvent.keyboard("{ArrowDown}{ArrowRight}");
  vi.useFakeTimers();
  fireEvent.mouseLeave(trigger.parentElement!);
  act(() => vi.advanceTimersByTime(150));
  expect(submenu()).toBeNull();
  expect(trigger).toHaveFocus();
});
