// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerVolumeControl } from "../../src/features/player/components/PlayerVolumeControl";
import { zhCN } from "../../src/locales/zh-CN";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("M8-R97 PlayerVolumeControl", () => {
  it("icon button toggles mute", () => {
    const onSetVolume = vi.fn();
    const { rerender } = render(
      <PlayerVolumeControl
        volume={60}
        muted={false}
        onSetVolume={onSetVolume}
        onDragChange={vi.fn()}
      />,
    );

    const btn = screen.getByRole("button", { name: zhCN.player.mute });
    expect(btn).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(btn);
    expect(onSetVolume).toHaveBeenCalledWith(60, true);

    rerender(
      <PlayerVolumeControl
        volume={60}
        muted={true}
        onSetVolume={onSetVolume}
        onDragChange={vi.fn()}
      />,
    );
    const unmuteBtn = screen.getByRole("button", { name: zhCN.player.unmute });
    expect(unmuteBtn).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(unmuteBtn);
    expect(onSetVolume).toHaveBeenCalledWith(60, false);
  });

  it("icon has three states: muted/0, low (1-49), high (50-100)", () => {
    const { container, rerender } = render(
      <PlayerVolumeControl
        volume={0}
        muted={false}
        onSetVolume={vi.fn()}
        onDragChange={vi.fn()}
      />,
    );
    expect(container.querySelector('[data-icon="volume-muted"]')).toBeInTheDocument();

    rerender(
      <PlayerVolumeControl
        volume={80}
        muted={true}
        onSetVolume={vi.fn()}
        onDragChange={vi.fn()}
      />,
    );
    expect(container.querySelector('[data-icon="volume-muted"]')).toBeInTheDocument();

    rerender(
      <PlayerVolumeControl
        volume={1}
        muted={false}
        onSetVolume={vi.fn()}
        onDragChange={vi.fn()}
      />,
    );
    expect(container.querySelector('[data-icon="volume-low"]')).toBeInTheDocument();

    rerender(
      <PlayerVolumeControl
        volume={49}
        muted={false}
        onSetVolume={vi.fn()}
        onDragChange={vi.fn()}
      />,
    );
    expect(container.querySelector('[data-icon="volume-low"]')).toBeInTheDocument();

    rerender(
      <PlayerVolumeControl
        volume={50}
        muted={false}
        onSetVolume={vi.fn()}
        onDragChange={vi.fn()}
      />,
    );
    expect(container.querySelector('[data-icon="volume-high"]')).toBeInTheDocument();
  });

  it("expands on hover or focus, collapses 600 ms after pointer leaves, and stays open while dragging", () => {
    vi.useFakeTimers();
    const onDragChange = vi.fn();
    const { container } = render(
      <PlayerVolumeControl
        volume={50}
        muted={false}
        onSetVolume={vi.fn()}
        onDragChange={onDragChange}
      />,
    );

    const group = container.querySelector(".mp-player-volume-group") as HTMLElement;
    const btn = screen.getByRole("button", { name: zhCN.player.mute });
    expect(group).not.toHaveClass("mp-player-volume-group--expanded");

    // Hover expands and collapses 600 ms after leave
    fireEvent.pointerEnter(group);
    expect(group).toHaveClass("mp-player-volume-group--expanded");

    fireEvent.pointerLeave(group);
    act(() => {
      vi.advanceTimersByTime(599);
    });
    expect(group).toHaveClass("mp-player-volume-group--expanded");
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(group).not.toHaveClass("mp-player-volume-group--expanded");

    // Focus expands and blur collapses after 600 ms
    fireEvent.focus(btn);
    expect(group).toHaveClass("mp-player-volume-group--expanded");
    fireEvent.blur(btn, { relatedTarget: null });
    act(() => {
      vi.advanceTimersByTime(600);
    });
    expect(group).not.toHaveClass("mp-player-volume-group--expanded");

    // Dragging prevents collapse even after pointer leaves; release schedules 600 ms collapse
    fireEvent.pointerEnter(group);
    const slider = screen.getByRole("slider", { name: zhCN.player.volumeLabel });
    fireEvent.pointerDown(slider);
    expect(onDragChange).toHaveBeenCalledWith(true);

    fireEvent.pointerLeave(group);
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(group).toHaveClass("mp-player-volume-group--expanded");

    fireEvent.pointerUp(slider);
    expect(onDragChange).toHaveBeenCalledWith(false);
    expect(group).toHaveClass("mp-player-volume-group--expanded");
    act(() => {
      vi.advanceTimersByTime(600);
    });
    expect(group).not.toHaveClass("mp-player-volume-group--expanded");
  });

  it("wheel adjusts volume by ±5 clamped to 0-100", () => {
    const onSetVolume = vi.fn();
    const { container, rerender } = render(
      <PlayerVolumeControl
        volume={50}
        muted={false}
        onSetVolume={onSetVolume}
        onDragChange={vi.fn()}
      />,
    );
    const group = container.querySelector(".mp-player-volume-group") as HTMLElement;

    fireEvent.wheel(group, { deltaY: -100 });
    expect(onSetVolume).toHaveBeenLastCalledWith(55, false);

    fireEvent.wheel(group, { deltaY: 100 });
    expect(onSetVolume).toHaveBeenLastCalledWith(45, false);

    rerender(
      <PlayerVolumeControl
        volume={98}
        muted={false}
        onSetVolume={onSetVolume}
        onDragChange={vi.fn()}
      />,
    );
    fireEvent.wheel(group, { deltaY: -100 });
    expect(onSetVolume).toHaveBeenLastCalledWith(100, false);

    rerender(
      <PlayerVolumeControl
        volume={2}
        muted={false}
        onSetVolume={onSetVolume}
        onDragChange={vi.fn()}
      />,
    );
    fireEvent.wheel(group, { deltaY: 100 });
    expect(onSetVolume).toHaveBeenLastCalledWith(0, false);
  });

  it("dragging while muted unmutes", () => {
    const onSetVolume = vi.fn();
    const { container } = render(
      <PlayerVolumeControl
        volume={40}
        muted={true}
        onSetVolume={onSetVolume}
        onDragChange={vi.fn()}
      />,
    );
    const group = container.querySelector(".mp-player-volume-group") as HTMLElement;
    fireEvent.pointerEnter(group);
    const slider = screen.getByRole("slider", { name: zhCN.player.volumeLabel });
    expect(slider).toHaveValue("0");

    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: "25" } });
    expect(onSetVolume).toHaveBeenCalledWith(25, false);
  });

  it("disables button and slider when volume is null", () => {
    const onSetVolume = vi.fn();
    const { container } = render(
      <PlayerVolumeControl
        volume={null}
        muted={false}
        onSetVolume={onSetVolume}
        onDragChange={vi.fn()}
      />,
    );
    const group = container.querySelector(".mp-player-volume-group") as HTMLElement;
    const btn = screen.getByRole("button", { name: zhCN.player.mute });
    expect(btn).toBeDisabled();

    fireEvent.pointerEnter(group);
    const slider = screen.getByRole("slider", { name: zhCN.player.volumeLabel });
    expect(slider).toBeDisabled();

    fireEvent.wheel(group, { deltaY: -100 });
    expect(onSetVolume).not.toHaveBeenCalled();
  });
});
