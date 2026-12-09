// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OpenedPlayback, PlaybackBootstrapResult, PlaybackPort } from "../../src/features/viewer";

const lifecycle = vi.hoisted(() => ({
  reopen: undefined as undefined | ((attempt: number, poster?: unknown, name?: unknown) => void),
  reset: undefined as undefined | (() => void),
}));

vi.mock("../../src/ipc/viewerWindowControls", () => ({
  minimizeCurrentViewerWindow: vi.fn(),
  toggleMaximizeCurrentViewerWindow: vi.fn(),
  subscribeViewerLifecycleEvents: (
    reopen: (attempt: number, poster?: unknown, name?: unknown) => void,
    reset: () => void,
  ) => {
    lifecycle.reopen = reopen;
    lifecycle.reset = reset;
    return () => {
      lifecycle.reopen = undefined;
      lifecycle.reset = undefined;
    };
  },
}));

import { ViewerBootstrapShell } from "../../src/ViewerBootstrapShell";

let nextFrame = 1;
let frames = new Map<number, FrameRequestCallback>();

function flushAnimationFrames(): void {
  const queued = [...frames.entries()];
  frames.clear();
  for (const [, callback] of queued) callback(performance.now());
}

const ENTRY_NAME = "展览记录_1.mp4";

const videoOpened: OpenedPlayback = {
  playbackId: "pb-1",
  windowId: "viewer-1",
  generation: 1,
  entryId: "vid-1",
  name: ENTRY_NAME,
  state: "playing",
  film: { items: [{ entryId: "vid-1", name: "展览记录_1.mp4", category: "video" }], currentIndex: 0 },
};

const port: PlaybackPort = {
  control: vi.fn(async () => videoOpened),
  minimizeWindow: vi.fn(async () => undefined),
  close: vi.fn(async () => ({ closed: true as const })),
  requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
  subscribeEvents: vi.fn(() => () => undefined),
  readImage: vi.fn(async () => ({ blobUrl: "blob:image", width: 1280, height: 720 })),
  readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
  release: vi.fn(),
};

beforeEach(() => {
  nextFrame = 1;
  frames = new Map();
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    const id = nextFrame++;
    frames.set(id, callback);
    return id;
  });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => frames.delete(id));
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("VWR-B22 closing the player while it is still loading", () => {
  it("vwr_b22a_bootstrap_loading_shows_window_bar", () => {
    render(
      <ViewerBootstrapShell
        bootstrap={() => new Promise(() => undefined)}
        port={port}
        onCloseWindow={vi.fn()}
        kindHint="player"
        initialTitle={ENTRY_NAME}
      />,
    );

    // The same bar as PlayerPage: same component, classes, position, window buttons.
    const bar = screen.getByRole("banner");
    expect(bar).toHaveClass("mp-viewer-topbar", "mp-player-topbar", "mp-player-chrome");
    expect(bar.parentElement).toHaveClass("mp-viewer-root", "mp-player-root");
    expect(bar).toHaveAttribute("data-tauri-drag-region");
    // VWR-B22a: always visible while loading (no auto-hide before playback).
    expect(bar).not.toHaveAttribute("inert");
    expect(bar).not.toHaveAttribute("aria-hidden");
    expect(screen.getByRole("button", { name: "最小化窗口" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "最大化或还原窗口" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "关闭窗口" })).toBeInTheDocument();
    // VWR-B22-R3: same actions area as PlayerPage — the ⋯ button is present,
    // disabled until bootstrap hands out the capabilities.
    expect(screen.getByRole("button", { name: "更多操作" })).toBeDisabled();
    expect(document.querySelectorAll(".mp-viewer-topbar-actions button")).toHaveLength(4);
    expect(screen.getByText(ENTRY_NAME)).toBeInTheDocument();
    // VWR-B22a: the window buttons work during loading.
    fireEvent.click(screen.getByRole("button", { name: "最小化窗口" }));
    expect(port.minimizeWindow).toHaveBeenCalledTimes(1);
    // The loading cover is untouched.
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();

    cleanup();
    render(
      <ViewerBootstrapShell
        bootstrap={() => new Promise(() => undefined)}
        port={port}
        onCloseWindow={vi.fn()}
        kindHint="player"
      />,
    );
    // No early local-index name yet -> empty title, bar still there.
    expect(screen.getByRole("banner")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "关闭窗口" })).toBeInTheDocument();
    expect(document.querySelector(".mp-viewer-title")?.textContent).toBe("");
  });

  it("vwr_b22b_close_during_bootstrap_cancels_open", async () => {
    let resolveBootstrap!: (result: PlaybackBootstrapResult) => void;
    const bootstrap = () =>
      new Promise<PlaybackBootstrapResult>((res) => {
        resolveBootstrap = res;
      });
    const onCloseWindow = vi.fn();
    const onStageReady = vi.fn();
    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={port}
        onCloseWindow={onCloseWindow}
        onStageReady={onStageReady}
        kindHint="player"
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "关闭窗口" }));
    expect(onCloseWindow).toHaveBeenCalledTimes(1);
    // VWR-B22b-R4: repeat close requests (button, Escape) are idempotent.
    fireEvent.click(screen.getByRole("button", { name: "关闭窗口" }));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCloseWindow).toHaveBeenCalledTimes(1);

    // The pending open lands afterwards: it must not start the player.
    await act(async () => {
      resolveBootstrap({ opened: videoOpened, expectedSessionId: "sess-1" });
    });
    // ...and no reveal/ready signal is left pending behind the closed window.
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });

    expect(screen.queryByTestId("player-native-surface")).not.toBeInTheDocument();
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(onStageReady).not.toHaveBeenCalled();
    expect(port.control).not.toHaveBeenCalled();
  });

  it("vwr_b22b_escape_during_bootstrap_closes_the_window_too", () => {
    const onCloseWindow = vi.fn();
    const onStageReady = vi.fn();
    render(
      <ViewerBootstrapShell
        bootstrap={() => new Promise(() => undefined)}
        port={port}
        onCloseWindow={onCloseWindow}
        onStageReady={onStageReady}
        kindHint="player"
      />,
    );

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCloseWindow).toHaveBeenCalledTimes(1);

    flushAnimationFrames();
    flushAnimationFrames();
    expect(onStageReady).not.toHaveBeenCalled();
  });

  it("vwr_b22a_reopen_updates_the_loading_bar_title", () => {
    render(
      <ViewerBootstrapShell
        bootstrap={() => new Promise(() => undefined)}
        port={port}
        onCloseWindow={vi.fn()}
        kindHint="player"
        initialTitle="旧文件.mp4"
      />,
    );
    expect(document.querySelector(".mp-viewer-title")?.textContent).toBe("旧文件.mp4");

    // Warm reopen for another entry: the bar follows the event's name ...
    act(() => lifecycle.reopen?.(2, undefined, "新番 EP01.mkv"));
    expect(document.querySelector(".mp-viewer-title")?.textContent).toBe("新番 EP01.mkv");

    // ... and an open whose local probe knows nothing shows an empty title.
    act(() => lifecycle.reopen?.(3));
    expect(document.querySelector(".mp-viewer-title")?.textContent).toBe("");
  });

  it("vwr_b22b_reset_then_reopen_announces_the_new_attempt", async () => {
    const bootstrap = () => new Promise<PlaybackBootstrapResult>(() => undefined);
    const onCloseWindow = vi.fn();
    const onStageReady = vi.fn();
    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={port}
        onCloseWindow={onCloseWindow}
        onStageReady={onStageReady}
        kindHint="player"
        initialAttempt={1}
      />,
    );

    // Close during load: only attempt 1's ready signal is suppressed.
    fireEvent.click(screen.getByRole("button", { name: "关闭窗口" }));
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).not.toHaveBeenCalled();

    // The host parks the window (reset), then hands it a NEW attempt. The
    // close must not suppress it: the ready signal is announced right away,
    // without waiting on the host's 1.5 s reveal fallback.
    act(() => lifecycle.reset?.());
    act(() => lifecycle.reopen?.(2, undefined, ENTRY_NAME));
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).toHaveBeenCalledTimes(1);
    expect(onStageReady).toHaveBeenCalledWith(2);
    expect(onCloseWindow).toHaveBeenCalledTimes(1);
  });
});
