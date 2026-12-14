// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SortMenu } from "../../src/components/SortMenu";

const options = [
  { value: "name", label: "名称" },
  { value: "size", label: "大小" },
];

describe("SortMenu (LIB-B28)", () => {
  it("opens from the trigger, selects an option, and restores focus", () => {
    const onChange = vi.fn();
    render(<SortMenu label="排序" value="name" options={options} compact={false} onChange={onChange} />);
    const trigger = screen.getByRole("button", { name: "排序" });
    expect(trigger.className).toContain("mp-sort-trigger");
    expect(trigger).toHaveTextContent("名称");
    fireEvent.click(trigger);
    expect(screen.getByRole("menu", { name: "排序" })).toBeTruthy();
    fireEvent.click(screen.getByRole("menuitemradio", { name: "大小" }));
    expect(onChange).toHaveBeenCalledWith("size");
    expect(document.querySelector(".mp-sort-popover")).toBeNull();
    expect(trigger).toHaveFocus();
  });

  it("shows the current option label on the trigger", () => {
    const { rerender } = render(<SortMenu label="排序" value="name" options={options} compact={false} onChange={vi.fn()} />);
    expect(screen.getByRole("button", { name: "排序" })).toHaveTextContent("名称");
    rerender(<SortMenu label="排序" value="size" options={options} compact={false} onChange={vi.fn()} />);
    expect(screen.getByRole("button", { name: "排序" })).toHaveTextContent("大小");
  });

  it("compacts to the shared 32 px icon button", () => {
    render(<SortMenu label="排序" value="name" options={options} compact onChange={vi.fn()} />);
    const trigger = screen.getByRole("button", { name: "排序" });
    expect(trigger.className).toContain("mp-sort-icon");
    expect(trigger.className).toContain("mp-icon-button--md");
    expect(document.querySelector(".mp-sort-trigger")).toBeNull();
    fireEvent.click(trigger);
    expect(screen.getByRole("menuitemradio", { name: "名称" })).toHaveAttribute("aria-checked", "true");
  });

  it("renders extra menu content through the close helper", () => {
    const onExtra = vi.fn();
    render(<SortMenu label="排序" value="name" options={options} compact={false} onChange={vi.fn()}
      menuExtra={(close) => <button type="button" onClick={() => { onExtra(); close(true); }}>文件夹优先</button>} />);
    fireEvent.click(screen.getByRole("button", { name: "排序" }));
    fireEvent.click(screen.getByRole("button", { name: "文件夹优先" }));
    expect(onExtra).toHaveBeenCalledOnce();
    expect(document.querySelector(".mp-sort-popover")).toBeNull();
  });
});
