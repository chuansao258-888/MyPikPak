// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  AUTO_HIDE_DELAY_MS,
  PlayerPage,
  type PlayerPort,
  type PlayerState,
} from "../../src/features/player";
import type { OpenedPlayback, PlaybackPort } from "../../src/features/viewer";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function createPointerFocusPorts() {
  const opened: OpenedPlayback = {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: "e-1",
    name: "demo.mp4",
    state: "playing",
    film: {
      items: [
        { entryId: "e-1", name: "item-1", category: "video" },
        { entryId: "e-2", name: "item-2", category: "video" },
      ],
      currentIndex: 0,
    },
  };
  const currentState: PlayerState = {
    phase: "playing",
    positionMs: 120_000,
    durationMs: 600_000,
    variantId: "720p",
    variants: [{ id: "720p", label: "P720", selectable: true }],
    rate: "R1_0",
    volume: 80,
    muted: false,
    tracks: [],
  };

  const playbackPort: PlaybackPort = {
    open: vi.fn(async () => opened),
    control: vi.fn(async () => ({ ...opened })),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img-1", width: 800, height: 600 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb-1" })),
    release: vi.fn(),
  };

  const playerPort: PlayerPort = {
    getInitialState: () => currentState,
    seek: vi.fn(async ({ positionMs }) => ({ positionMs })),
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
    switchVariant: vi.fn(async ({ variantId }) => ({ variantId })),
    selectTrack: vi.fn(async ({ trackId }) => ({ trackId: trackId ?? undefined })),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: vi.fn(async () => ({ ...opened, generation: 2 })),
    listExternalPlayers: vi.fn(async () => []),
    launchExternal: vi.fn(async () => ({ launched: true })),
    subscribePlayerEvents: vi.fn(() => () => undefined),
  };

  return { opened, playbackPort, playerPort, currentState };
}

function renderPlayer() {
  const { opened, playbackPort, playerPort } = createPointerFocusPorts();
  render(
    <PlayerPage
      port={playbackPort}
      playerPort={playerPort}
      entryId="e-1"
      sessionId="s1"
      initialOpened={opened}
    />,
  );
  return { root: screen.getByRole("main") };
}

describe("VWR-B21 pointer use of the player controls", () => {
  it("vwr_b21a_pointer_focus_does_not_block_autohide", () => {
    vi.useFakeTimers();
    const { root } = renderPlayer();
    const playBtn = screen.getByRole("button", { name: "暂停" });

    // A mouse press hands focus to the control; that must not pin the chrome.
    act(() => {
      fireEvent.pointerDown(playBtn);
      playBtn.focus();
    });
    expect(playBtn).toHaveFocus();

    act(() => {
      vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS);
    });

    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(true);
    // VWR-B21c: hidden chrome holds no focus — it moved to the picture first.
    expect(document.activeElement).toBe(root);
  });

  it("vwr_b21a_keyboard_focus_blocks_autohide", () => {
    vi.useFakeTimers();
    const { root } = renderPlayer();
    const playBtn = screen.getByRole("button", { name: "暂停" });

    // Tab (no pointer press) hands focus over: keyboard focus keeps pinning the chrome.
    act(() => {
      playBtn.focus();
    });
    expect(playBtn).toHaveFocus();

    act(() => {
      vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS * 2);
    });

    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(false);
    expect(playBtn).toHaveFocus();
  });

  it("vwr_b21b_pointer_release_of_the_volume_slider_returns_focus_to_the_picture", () => {
    vi.useFakeTimers();
    const { root } = renderPlayer();
    const volumeSlider = screen.getByRole("slider", { name: "音量" });

    act(() => {
      fireEvent.pointerDown(volumeSlider);
      volumeSlider.focus();
      fireEvent.pointerUp(volumeSlider, { clientX: 40 });
    });

    expect(document.activeElement).toBe(root);
    expect(volumeSlider).not.toHaveFocus();

    act(() => {
      vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS);
    });
    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(true);
  });

  it("vwr_b21b_keyboard_use_of_a_control_keeps_focus_on_the_control", () => {
    const { root } = renderPlayer();
    const playBtn = screen.getByRole("button", { name: "暂停" });

    act(() => {
      playBtn.focus();
    });
    fireEvent.keyDown(playBtn, { key: "Enter" });
    fireEvent.pointerUp(playBtn);

    expect(document.activeElement).toBe(playBtn);
    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(false);
  });

  it("vwr_b21d_pointer_then_keyboard_move_keeps_focus_on_the_controls", () => {
    vi.useFakeTimers();
    const { root } = renderPlayer();
    const playBtn = screen.getByRole("button", { name: "暂停" });
    const volumeSlider = screen.getByRole("slider", { name: "音量" });

    // The pointer grabs a control first ...
    act(() => {
      fireEvent.pointerDown(playBtn);
      playBtn.focus();
    });
    // ... then the keyboard takes over and moves focus onward.
    fireEvent.keyDown(playBtn, { key: "Tab" });
    act(() => {
      volumeSlider.focus();
      fireEvent.pointerUp(playBtn);
    });

    // The pending pointer release must not yank focus back to the picture:
    // the modality flipped to keyboard before it.
    expect(volumeSlider).toHaveFocus();
    // Keyboard focus pins the chrome (VWR-B21a, mirrored after the flip).
    act(() => {
      vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS * 2);
    });
    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(false);
    expect(volumeSlider).toHaveFocus();
  });

  it("vwr_b21d_pointercancel_returns_focus_to_the_picture", () => {
    vi.useFakeTimers();
    const { root } = renderPlayer();
    const volumeSlider = screen.getByRole("slider", { name: "音量" });

    // A cancelled pointer gesture (system takeover, pointercancel) ends the
    // pointer interaction just like a release: the picture owns focus again.
    act(() => {
      fireEvent.pointerDown(volumeSlider);
      volumeSlider.focus();
      fireEvent.pointerCancel(volumeSlider);
    });

    expect(document.activeElement).toBe(root);
    expect(volumeSlider).not.toHaveFocus();

    act(() => {
      vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS);
    });
    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(true);
  });
});
