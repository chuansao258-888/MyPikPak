import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CollectionRecentSubmenu } from "../../src/components/CollectionRecentSubmenu";

const recent = [{ id: "recent", name: "最近合集" }];
const labels = { add: "加入合集", recentAria: "最近使用的合集", choose: "选择合集…" };

function rect(left: number, top: number, width: number, height: number) {
  return { left, top, width, height, right: left + width, bottom: top + height, x: left, y: top, toJSON: () => ({}) } as DOMRect;
}

function mockRect(element: Element, getRect: () => DOMRect) {
  vi.spyOn(element, "getBoundingClientRect").mockImplementation(getRect);
}

function renderPositionedMenu(parent: DOMRect, viewportWidth: number) {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: viewportWidth });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: 700 });
  render(<div role="menu" aria-label="条目操作" className="mp-context-menu"><CollectionRecentSubmenu labels={labels} recent={recent} onChoose={vi.fn()} onChoosePicker={vi.fn()} /></div>);
  const wrapper = screen.getByRole("menuitem", { name: "加入合集" }).parentElement!;
  const trigger = screen.getByRole("menuitem", { name: "加入合集" });
  fireEvent.mouseEnter(wrapper);
  const submenu = screen.getByRole("menu", { name: "最近使用的合集" });
  const wrapperRect = rect(108, 120, 180, 32);
  mockRect(wrapper, () => wrapperRect);
  mockRect(trigger, () => rect(112, 140, 172, 32));
  mockRect(wrapper.parentElement!, () => parent);
  mockRect(submenu, () => rect(Number(submenu.style.left.replace("px", "") || 0), Number(submenu.style.top.replace("px", "") || 0), 220, 120));
  act(() => window.dispatchEvent(new Event("resize")));
  return { wrapper, submenu, parent };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it("COL-4-R2 keeps the trigger label, trailing chevron, hover, click, keyboard, surface, and picker", () => {
  const onChoosePicker = vi.fn();
  render(<CollectionRecentSubmenu labels={labels} recent={recent} onChoose={vi.fn()} onChoosePicker={onChoosePicker} />);
  const trigger = screen.getByRole("menuitem", { name: "加入合集" });
  expect(trigger.textContent).toBe("加入合集");
  expect(trigger.lastElementChild).toHaveAttribute("data-icon", "chevron-right");

  fireEvent.mouseEnter(trigger.parentElement!);
  const submenu = screen.getByRole("menu", { name: "最近使用的合集" });
  expect(submenu).toHaveClass("mp-drive-menu", "mp-glass", "mp-glass-menu", "mp-context-menu");
  fireEvent.click(trigger);
  fireEvent.keyDown(trigger, { key: "ArrowRight" });
  expect(submenu).toBeInTheDocument();
  fireEvent.click(screen.getByRole("menuitem", { name: "选择合集…" }));
  expect(onChoosePicker).toHaveBeenCalledOnce();
});

it("COL-4-R2a places the submenu outside the parent menu on the right", () => {
  const { submenu, parent } = renderPositionedMenu(rect(100, 100, 200, 220), 1440);
  const box = submenu.getBoundingClientRect();
  expect(box.left).toBe(parent.right + 4);
  expect(box.left >= parent.right || box.right <= parent.left).toBe(true);
  expect(box.top).toBe(140);
});

it("COL-4-R2a flips the submenu left without intersecting the parent menu", () => {
  const { submenu, parent } = renderPositionedMenu(rect(1100, 100, 200, 220), 1440);
  const box = submenu.getBoundingClientRect();
  expect(box.right).toBe(parent.left - 4);
  expect(box.left >= parent.right || box.right <= parent.left).toBe(true);
});

it("LC-43 portals the submenu beside the parent at the viewport edge and keeps it inside", () => {
  const { submenu } = renderPositionedMenu(rect(1100, 100, 200, 220), 1440);
  expect(submenu.parentElement).toBe(document.body);
  expect(screen.getByRole("menu", { name: "条目操作" }).contains(submenu)).toBe(false);
  expect(submenu.style.position).toBe("fixed");
  const box = submenu.getBoundingClientRect();
  expect(box.left).toBeGreaterThanOrEqual(8);
  expect(box.right).toBeLessThanOrEqual(1440 - 8);
});

it("COL-4-R2a keeps the submenu open while the pointer crosses the gap", () => {
  vi.useFakeTimers();
  const { wrapper, submenu } = renderPositionedMenu(rect(100, 100, 200, 220), 1440);
  fireEvent.mouseLeave(wrapper);
  act(() => vi.advanceTimersByTime(149));
  fireEvent.mouseEnter(submenu);
  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByRole("menu", { name: "最近使用的合集" })).toBeInTheDocument();
});

it("COL-4-R2a closes 150ms after the pointer leaves the menu surfaces", () => {
  vi.useFakeTimers();
  const { wrapper } = renderPositionedMenu(rect(100, 100, 200, 220), 1440);
  fireEvent.mouseLeave(wrapper);
  act(() => vi.advanceTimersByTime(149));
  expect(screen.getByRole("menu", { name: "最近使用的合集" })).toBeInTheDocument();
  act(() => vi.advanceTimersByTime(1));
  expect(screen.queryByRole("menu", { name: "最近使用的合集" })).not.toBeInTheDocument();
});
