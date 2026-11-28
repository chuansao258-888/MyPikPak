// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OpenedPlayback, PlaybackPort } from "../../src/features/viewer";

const lifecycle = vi.hoisted(() => ({
  reopen: undefined as undefined | (() => void),
  reset: undefined as undefined | (() => void),
}));

vi.mock("../../src/ipc/viewerWindowControls", () => ({
  minimizeCurrentViewerWindow: vi.fn(),
  toggleMaximizeCurrentViewerWindow: vi.fn(),
  subscribeViewerLifecycleEvents: (reopen: () => void, reset: () => void) => {
    lifecycle.reopen = reopen;
    lifecycle.reset = reset;
    return () => {
      lifecycle.reopen = undefined;
      lifecycle.reset = undefined;
    };
  },
}));

import { ViewerBootstrapShell } from "../../src/viewerMain";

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
  it("signals once after the new media stage has been painted and resets before a reopen", async () => {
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
    const onStageReady = vi.fn(() => {
      stageWasPresent.push(document.querySelector(".mp-player-stage") !== null);
    });

    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={port}
        onCloseWindow={vi.fn()}
        onStageReady={onStageReady}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("player-native-surface")).toBeInTheDocument());
    await act(async () => await Promise.resolve());
    await new Promise((resolve) => window.setTimeout(resolve, 610));
    await act(async () => await Promise.resolve());
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });
    expect(onStageReady).toHaveBeenCalledTimes(1);
    expect(stageWasPresent).toEqual([true]);

    await act(async () => lifecycle.reopen?.());
    expect(screen.queryByTestId("player-native-surface")).not.toBeInTheDocument();

    await act(async () => resolveSecond?.({ expectedSessionId: "session-1", opened: opened(2) }));
    await waitFor(() => expect(screen.getByTestId("player-native-surface")).toBeInTheDocument());
    await act(async () => await Promise.resolve());
    await new Promise((resolve) => window.setTimeout(resolve, 610));
    await act(async () => await Promise.resolve());
    await act(async () => {
      flushAnimationFrames();
      flushAnimationFrames();
    });

    expect(onStageReady).toHaveBeenCalledTimes(2);
    expect(stageWasPresent).toEqual([true, true]);
  });
});
