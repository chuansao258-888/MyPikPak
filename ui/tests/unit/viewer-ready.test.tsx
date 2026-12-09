// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OpenedPlayback, PlaybackPort } from "../../src/features/viewer";

const lifecycle = vi.hoisted(() => ({
  reopen: undefined as undefined | ((attempt: number) => void),
  reset: undefined as undefined | (() => void),
}));

vi.mock("../../src/ipc/viewerWindowControls", () => ({
  minimizeCurrentViewerWindow: vi.fn(),
  toggleMaximizeCurrentViewerWindow: vi.fn(),
  subscribeViewerLifecycleEvents: (reopen: (attempt: number) => void, reset: () => void) => {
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

function opened(generation: number): OpenedPlayback {
  return {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation,
    entryId: `e-${generation}`,
    name: `movie-${generation}.mp4`,
    state: "playing",
    film: {
      items: [{ entryId: `e-${generation}`, name: `movie-${generation}.mp4`, category: "video" }],
      currentIndex: 0,
    },
  };
}

const port: PlaybackPort = {
  control: vi.fn(),
  close: vi.fn(async () => ({ closed: true as const })),
  requestHostAction: vi.fn(),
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

describe("ViewerBootstrapShell ready signal", () => {
  // VWR-B17: a player-kind window shows the loading cover (black stage +
  // spinner), never the text placeholder, while bootstrap is still loading.
  it("VWR-B17 player_bootstrap_loading_renders_cover_not_text", () => {
    render(<ViewerBootstrapShell bootstrap={() => new Promise(() => undefined)} port={port} onCloseWindow={vi.fn()} kindHint="player" />);
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover--loading")).toBeInTheDocument();
    expect(screen.queryByText("正在初始化查看器…")).not.toBeInTheDocument();
  });

  // VWR-B17: the reveal signal fires while bootstrap is still loading — the
  // window must not wait for `opened` — exactly once per attempt (PV2-P02).
  it("VWR-B17 stage_ready_fires_while_bootstrap_loading_for_player", async () => {
    const onStageReady = vi.fn();
    render(
      <ViewerBootstrapShell
        bootstrap={() => new Promise(() => undefined)}
        port={port}
        onCloseWindow={vi.fn()}
        onStageReady={onStageReady}
        kindHint="player"
        initialAttempt={7}
      />,
    );
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).toHaveBeenCalledTimes(1);
    expect(onStageReady).toHaveBeenCalledWith(7);

    // Extra frames never re-signal the same attempt.
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).toHaveBeenCalledTimes(1);

    // A warm reopen is a new attempt: the cover repaints and signals once.
    await act(async () => lifecycle.reopen?.(9));
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).toHaveBeenCalledTimes(2);
    expect(onStageReady).toHaveBeenLastCalledWith(9);
  });

  // VWR-B17 "image/text viewers unchanged": the media shell keeps the text
  // placeholder while loading and only signals after the content is ready.
  it("VWR-B17 image_bootstrap_loading_unchanged", async () => {
    const onStageReady = vi.fn();
    let resolve: ((value: { expectedSessionId: string; opened: OpenedPlayback }) => void) | undefined;
    render(
      <ViewerBootstrapShell
        bootstrap={() =>
          new Promise((res) => {
            resolve = res;
          })
        }
        port={port}
        onCloseWindow={vi.fn()}
        onStageReady={onStageReady}
        initialAttempt={4}
      />,
    );
    expect(screen.getByText("正在初始化查看器…")).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover")).toBeNull();

    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).not.toHaveBeenCalled();

    await act(async () => resolve?.({ expectedSessionId: "session-1", opened: { ...opened(1), entryId: "img-1", film: { items: [{ entryId: "img-1", name: "pic.jpg", category: "image" }], currentIndex: 0 } } }));
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).toHaveBeenCalledTimes(1);
    expect(onStageReady).toHaveBeenCalledWith(4);
  });

  // PV2-P02: readiness de-dup keys on the open attempt handed by the host.
  it("signals once after double rAF without waiting for media cover work and resets before a reopen", async () => {
    let resolveSecond: ((value: { expectedSessionId: string; opened: OpenedPlayback }) => void) | undefined;
    const bootstrap = vi
      .fn()
      .mockResolvedValueOnce({ expectedSessionId: "session-1", opened: opened(1) })
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSecond = resolve;
          }),
      );
    const stageWasPresent: boolean[] = [];
    const onStageReady = vi.fn((attempt: number) => {
      stageWasPresent.push(document.querySelector(".mp-player-stage") !== null);
      void attempt;
    });

    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={port}
        onCloseWindow={vi.fn()}
        onStageReady={onStageReady}
        initialAttempt={1}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("player-native-surface")).toBeInTheDocument());
    await act(async () => await Promise.resolve());
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).toHaveBeenCalledTimes(1);
    expect(onStageReady).toHaveBeenLastCalledWith(1);
    expect(stageWasPresent).toEqual([true]);

    await act(async () => lifecycle.reopen?.(2));
    expect(screen.queryByTestId("player-native-surface")).not.toBeInTheDocument();

    await act(async () => resolveSecond?.({ expectedSessionId: "session-1", opened: opened(2) }));
    await waitFor(() => expect(screen.getByTestId("player-native-surface")).toBeInTheDocument());
    await act(async () => await Promise.resolve());
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });

    expect(onStageReady).toHaveBeenCalledTimes(2);
    expect(onStageReady).toHaveBeenLastCalledWith(2);
    expect(stageWasPresent).toEqual([true, true]);
  });
});
