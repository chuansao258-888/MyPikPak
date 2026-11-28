// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerLoadingCover } from "../../src/features/player/components/PlayerLoadingCover";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("M8-R96c loading cover", () => {
  it("shows a black cover, circular ring, and loading status without an image", () => {
    const { rerender } = render(
      <PlayerLoadingCover phase="loading" />,
    );
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover")).toHaveClass("mp-player-loading-cover--loading");
    expect(document.querySelector(".mp-player-loading-ring")).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover img")).toBeNull();
    vi.useFakeTimers();
    rerender(<PlayerLoadingCover phase="playing" />);
    act(() => vi.advanceTimersByTime(160));
    expect(screen.queryByRole("status", { name: "正在加载" })).not.toBeInTheDocument();
  });

  it("shows the same ring while buffering without the black loading class", () => {
    render(<PlayerLoadingCover phase="buffering" />);
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-ring")).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover")).not.toHaveClass("mp-player-loading-cover--loading");
  });
});
