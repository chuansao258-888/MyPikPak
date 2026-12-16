// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Button, ErrorState, IconButton, LoadingState } from "../../src/components";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("UIF R24 states", () => {
  it("loading_state_delays_150ms", () => {
    vi.useFakeTimers();
    const { container } = render(<LoadingState />);
    expect(container.firstChild).toBeNull();

    act(() => { vi.advanceTimersByTime(149); });
    expect(container.firstChild).toBeNull();

    act(() => { vi.advanceTimersByTime(1); });
    expect(container.querySelector(".mp-loading-state")).not.toBeNull();
    expect(container.querySelector(".mp-spinner")).not.toBeNull();
    expect(screen.getByRole("status")).toBeInTheDocument();
  });

  it("loading_state_skeleton_variant_renders_rows", () => {
    vi.useFakeTimers();
    const { container } = render(<LoadingState variant="skeleton" rows={2} label="正在读取" />);
    expect(container.firstChild).toBeNull();
    act(() => { vi.advanceTimersByTime(150); });
    expect(container.querySelector(".mp-loading-state--skeleton")).not.toBeNull();
    expect(container.querySelectorAll(".mp-loading-skeleton-row")).toHaveLength(2);
    expect(screen.getByRole("status")).toHaveAttribute("aria-label", "正在读取");
  });

  it("error_state_has_retry", () => {
    const retry = vi.fn();
    const { container, rerender } = render(
      <ErrorState title="加载失败" description="无法读取目录内容" retryLabel="重试" onRetry={retry} />,
    );
    expect(container.querySelector(".mp-empty-state")).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(retry).toHaveBeenCalledTimes(1);

    rerender(
      <ErrorState variant="inline" title="加载失败" description="无法读取目录内容" retryLabel="重试" onRetry={retry} />,
    );
    expect(container.querySelector(".mp-inline-notice--error")).toHaveTextContent("无法读取目录内容");
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(retry).toHaveBeenCalledTimes(2);
  });
});

describe("UIF R28 pending controls", () => {
  it("button_pending_blocks_double_submit", () => {
    const onClick = vi.fn();
    const { container, rerender } = render(<Button pending onClick={onClick}>保存</Button>);
    const pendingButton = screen.getByRole("button", { name: "保存" });
    expect(pendingButton).toHaveAttribute("aria-busy", "true");
    expect(pendingButton).toBeDisabled();
    expect(container.querySelector(".mp-spinner")).not.toBeNull();
    fireEvent.click(pendingButton);
    fireEvent.click(pendingButton);
    expect(onClick).not.toHaveBeenCalled();

    rerender(<Button onClick={onClick}>保存</Button>);
    const readyButton = screen.getByRole("button", { name: "保存" });
    expect(readyButton).not.toHaveAttribute("aria-busy");
    expect(container.querySelector(".mp-spinner")).toBeNull();
    fireEvent.click(readyButton);
    fireEvent.click(readyButton);
    expect(onClick).toHaveBeenCalledTimes(2);
  });

  it("icon_button_pending_blocks_double_submit", () => {
    const onClick = vi.fn();
    const { container, rerender } = render(
      <IconButton label="刷新" pending onClick={onClick}><span className="icon-mark" /></IconButton>,
    );
    const pendingButton = screen.getByRole("button", { name: "刷新" });
    expect(pendingButton).toHaveAttribute("aria-busy", "true");
    expect(pendingButton).toBeDisabled();
    expect(container.querySelector(".mp-spinner")).not.toBeNull();
    fireEvent.click(pendingButton);
    fireEvent.click(pendingButton);
    expect(onClick).not.toHaveBeenCalled();

    rerender(<IconButton label="刷新" onClick={onClick}><span className="icon-mark" /></IconButton>);
    const readyButton = screen.getByRole("button", { name: "刷新" });
    expect(container.querySelector(".mp-spinner")).toBeNull();
    expect(container.querySelector(".icon-mark")).not.toBeNull();
    fireEvent.click(readyButton);
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});
