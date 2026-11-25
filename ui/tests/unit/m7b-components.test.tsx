import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Radio, Slider, Toggle, WallpaperTile } from "../../src/components";

describe("M7b shared components", () => {
  it("Toggle toggles checked state and exposes switch semantics", () => {
    const onChange = vi.fn();
    render(<Toggle checked={false} ariaLabel="测试开关" onChange={onChange} />);
    const toggle = screen.getByRole("switch", { name: "测试开关" });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    fireEvent.click(toggle);
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it("Slider fires live onChange and commits on pointerUp or keyboard change", () => {
    const onChange = vi.fn();
    const onCommit = vi.fn();
    render(
      <Slider
        min={0}
        max={24}
        step={1}
        value={0}
        ariaLabel="背景模糊"
        valueText="0 px"
        onChange={onChange}
        onCommit={onCommit}
      />,
    );
    const slider = screen.getByRole("slider", { name: "背景模糊" });
    expect(slider).toHaveAttribute("aria-valuetext", "0 px");
    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: "8" } });
    expect(onChange).toHaveBeenCalledWith(8);
    expect(onCommit).not.toHaveBeenCalled();
    fireEvent.pointerUp(slider, { target: { value: "8" } });
    expect(onCommit).toHaveBeenCalledWith(8);
  });

  it("Radio selects option on change", () => {
    const onChange = vi.fn();
    render(<Radio name="proxy" label="系统代理" description="跟随系统" checked={false} onChange={onChange} />);
    const radio = screen.getByRole("radio", { name: /系统代理/ });
    expect(radio).not.toBeChecked();
    fireEvent.click(radio);
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it("WallpaperTile exposes pressed state and handles click", () => {
    const onSelect = vi.fn();
    render(<WallpaperTile label="默认壁纸" selected={true} onSelect={onSelect} />);
    const tile = screen.getByRole("button", { name: "默认壁纸" });
    expect(tile).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(tile);
    expect(onSelect).toHaveBeenCalledTimes(1);
  });
});
