import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CollectionRecentSubmenu } from "../../src/components/CollectionRecentSubmenu";

it("COL-4-R2 shows the concise trigger, trailing chevron, hover submenu, and picker", () => {
  render(<CollectionRecentSubmenu recent={[{ id: "recent", name: "最近合集" }]} onChoose={vi.fn()} onChoosePicker={vi.fn()} />);
  const trigger = screen.getByRole("menuitem", { name: "加入合集" });
  expect(trigger.textContent).toBe("加入合集");
  expect(trigger.lastElementChild).toHaveAttribute("data-icon", "chevron-right");

  fireEvent.mouseEnter(trigger.parentElement!);

  expect(screen.getByRole("menu", { name: "最近使用的合集" })).toBeInTheDocument();
  expect(screen.getByRole("menu", { name: "最近使用的合集" })).toHaveClass("mp-drive-menu", "mp-glass", "mp-glass-menu", "mp-context-menu");
  fireEvent.click(trigger);
  expect(screen.getByRole("menu", { name: "最近使用的合集" })).toBeInTheDocument();
  expect(screen.getByRole("menuitem", { name: "选择合集…" })).toBeInTheDocument();
});
