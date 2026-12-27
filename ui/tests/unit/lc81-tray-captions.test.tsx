// LC-81: a tray shows icons; the name of an action stands above the bar as soon as the pointer or the focus is on it.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ActionTray, Icon, IconButton, SelectionActionBar, type ActionTrayAction, type SelectionAction } from "../../src/components";
import { BatchRenameStatusTray } from "../../src/features/batch-rename";
import { DuplicatesView } from "../../src/features/duplicates/DuplicatesView";
import type { DuplicateEntry, DuplicatesPort } from "../../src/domain/duplicates";

// A name that waited for a timer or a frame would not come: neither ever fires here.
beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const action = (id: string, label: string, more: Partial<ActionTrayAction> = {}): ActionTrayAction =>
  ({ id, label, icon: <Icon name="star" />, onSelect: vi.fn(), ...more });
const star = action("star", "加星标");
const trash = action("trash", "移到回收站", { tone: "danger" });

const bar = (groups: SelectionAction[][] = [[star], [trash]], open = true) =>
  <div className="mp-shell"><SelectionActionBar menuLabel="所选项操作" open={open} groups={groups} /></div>;
const button = (name: string) => screen.getByRole("button", { name });
const holder = (name: string) => button(name).closest<HTMLElement>(".mp-tray-action")!;
const names = () => [...document.querySelectorAll(".mp-tray-caption")].map((node) => node.textContent);
const enter = (name: string, pointerType = "mouse") => fireEvent.pointerEnter(holder(name), { pointerType });
const leave = (name: string) => fireEvent.pointerLeave(holder(name), { pointerType: "mouse" });

it("lc81_the_name_stands_there_in_the_same_event_and_goes_with_the_pointer", () => {
  render(bar());
  expect(names()).toEqual([]);
  // Outside `act`, so nothing but the event itself can bring the name.
  const environment = globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean };
  const before = environment.IS_REACT_ACT_ENVIRONMENT;
  environment.IS_REACT_ACT_ENVIRONMENT = false;
  const pointer = (type: string, relatedTarget: Element) =>
    holder("加星标").dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: "mouse", relatedTarget }));
  pointer("pointerover", document.body);
  expect(names()).toEqual(["加星标"]);
  pointer("pointerout", document.body);
  expect(names()).toEqual([]);
  environment.IS_REACT_ACT_ENVIRONMENT = before;

  enter("加星标");
  const caption = document.querySelector(".mp-tray-caption")!;
  expect(caption).toHaveAttribute("aria-hidden", "true");
  expect(caption.parentElement).toBe(document.querySelector(".mp-shell"));
  expect(document.querySelector(".mp-selection-bar")!.nextElementSibling).toBe(caption);
  // One name at a time, also when the pointer goes on to the next action.
  leave("加星标");
  enter("移到回收站", "pen");
  expect(names()).toEqual(["移到回收站"]);
  leave("移到回收站");
  expect(names()).toEqual([]);
});

it("lc81_a_tray_button_has_one_name_and_other_icon_buttons_keep_their_title", () => {
  render(<>{bar()}<IconButton label="刷新">x</IconButton></>);
  for (const name of ["加星标", "移到回收站"]) {
    expect(button(name)).not.toHaveAttribute("title");
    expect(button(name)).toHaveTextContent("");
    expect(button(name).querySelector("[data-icon]")).not.toBeNull();
  }
  expect(button("刷新")).toHaveAttribute("title", "刷新");
});

it("lc81_a_disabled_action_shows_its_name", () => {
  const onSelect = vi.fn();
  render(<ActionTray menuLabel="所选项操作" open actions={[action("off", "停止", { disabled: true, onSelect }), action("busy", "写入", { pending: true, onSelect })]} />);
  for (const name of ["停止", "写入"]) {
    expect(button(name)).toBeDisabled();
    enter(name);
    expect(names()).toEqual([name]);
    fireEvent.click(holder(name));
    expect(names()).toEqual([]);
  }
  expect(onSelect).not.toHaveBeenCalled();
});

it("lc81_keyboard_focus_shows_the_name_and_escape_hides_it", () => {
  render(bar());
  const matches = Element.prototype.matches;
  let byKeyboard = false;
  vi.spyOn(Element.prototype, "matches").mockImplementation(function (this: Element, selector: string) {
    return selector === ":focus-visible" ? byKeyboard : matches.call(this, selector);
  });
  const focus = (name: string, keyboard: boolean) => {
    byKeyboard = keyboard;
    fireEvent.focus(button(name));
  };
  focus("加星标", false);
  expect(names()).toEqual([]);
  focus("加星标", true);
  expect(names()).toEqual(["加星标"]);
  const onKeyDown = vi.fn();
  window.addEventListener("keydown", onKeyDown, { once: true });
  fireEvent.keyDown(button("加星标"), { key: "Escape" });
  expect(names()).toEqual([]);
  // Esc still clears the selection behind the name.
  expect(onKeyDown).toHaveBeenCalledTimes(1);
  expect((onKeyDown.mock.calls[0]![0] as KeyboardEvent).defaultPrevented).toBe(false);
  focus("移到回收站", true);
  expect(names()).toEqual(["移到回收站"]);
  fireEvent.blur(button("移到回收站"));
  expect(names()).toEqual([]);
});

it("lc81_touch_shows_no_name", () => {
  render(bar());
  enter("加星标", "touch");
  expect(names()).toEqual([]);
  enter("加星标", "mouse");
  expect(names()).toEqual(["加星标"]);
});

it("lc81_a_press_the_menu_and_a_closing_bar_take_the_name_away", () => {
  const { rerender } = render(bar());
  enter("加星标");
  fireEvent.pointerDown(button("加星标"), { pointerType: "mouse" });
  expect(names()).toEqual([]);
  enter("加星标");
  // Enter or Space on the button is a click without a pointer.
  fireEvent.click(button("加星标"));
  expect(names()).toEqual([]);
  rerender(bar([[{ ...star, label: "取消星标" }], [trash]]));
  expect(names()).toEqual([]);

  enter("移到回收站");
  fireEvent.contextMenu(button("移到回收站"));
  expect(screen.getByRole("menu", { name: "所选项操作" })).toBeInTheDocument();
  expect(names()).toEqual([]);
  fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "移到回收站" }));
  expect(screen.queryByRole("menu")).toBeNull();
  expect(names()).toEqual([]);

  enter("移到回收站");
  expect(names()).toEqual(["移到回收站"]);
  rerender(bar(undefined, false));
  expect(names()).toEqual([]);
  rerender(bar());
  expect(names()).toEqual([]);
});

it("lc81_a_name_goes_with_its_action", () => {
  const share = action("share", "分享");
  // Each button lies at 100 px times its place in the bar and is 40 px wide.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return new DOMRect(100 * [...document.querySelectorAll(".mp-tray-action")].indexOf(this), 0, 40, 40);
  });
  const centre = () => document.querySelector<HTMLElement>(".mp-tray-caption")!.style.getPropertyValue("--tray-caption-centre");
  const { rerender } = render(bar([[share, star, trash]]));
  enter("加星标");
  expect(centre()).toBe("120px");
  // Another action goes: the button and its name stay, at the new place.
  const kept = button("加星标");
  rerender(bar([[star, trash]]));
  expect(button("加星标")).toBe(kept);
  expect(names()).toEqual(["加星标"]);
  expect(centre()).toBe("20px");
  rerender(bar([[trash]]));
  expect(names()).toEqual([]);
  rerender(bar([[star, trash]]));
  expect(names()).toEqual([]);
});

it("lc81_the_tray_of_duplicates_and_batch_rename_has_icons", async () => {
  vi.useRealTimers();
  const onStop = vi.fn();
  const iconOf = (name: string) => within(document.querySelector<HTMLElement>(".mp-action-tray")!).getByRole("button", { name }).querySelector("[data-icon]")?.getAttribute("data-icon");
  const tray = render(<BatchRenameStatusTray open onStop={onStop}
    progress={{ kind: "rename", index: 1, total: 3, currentName: "a.txt", running: true, stopped: false }} />);
  expect(iconOf("停止")).toBe("x");
  expect(button("停止")).toHaveTextContent("");
  fireEvent.click(button("停止"));
  expect(onStop).toHaveBeenCalledTimes(1);
  tray.unmount();

  const entry = (id: string, starred: boolean): DuplicateEntry =>
    ({ id, name: id, parentId: null, parentPath: "", modifiedAt: null, createdAt: "2024-01-01T00:00:00Z", starred, inCollections: 0 });
  const port = {
    find: async () => ({ generation: 1, coverage: { files: 2, filesWithHash: 2, building: false },
      groups: [{ contentHash: "hash", sizeBytes: 1, entries: [entry("keep", true), entry("remove", false)] }] }),
  } as unknown as DuplicatesPort;
  render(<DuplicatesView port={port} drivePort={{} as React.ComponentProps<typeof DuplicatesView>["drivePort"]} sessionId="session"
    scope={{ kind: "all" }} onBack={vi.fn()} onContentRevision={vi.fn()} />);
  await waitFor(() => expect(iconOf("移到回收站")).toBe("trash"));
  const trashButton = within(document.querySelector<HTMLElement>(".mp-action-tray")!).getByRole("button", { name: "移到回收站" });
  expect(trashButton).toHaveTextContent("");
  expect(trashButton).toHaveClass("mp-detail-action--danger");
});
