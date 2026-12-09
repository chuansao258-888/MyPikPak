// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  PlayerPage,
  type PlayerEvent,
  type PlayerPort,
  type PlayerState,
} from "../../src/features/player";
import type {
  OpenedPlayback,
  PlaybackBootstrapResult,
  PlaybackPort,
} from "../../src/features/viewer";
import { ViewerBootstrapShell } from "../../src/ViewerBootstrapShell";

const tauriListeners = vi.hoisted(() => ({
  byEvent: {} as Record<string, Array<(event: { payload: unknown }) => void>>,
}));

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({
    listen: (event: string, listener: (event: { payload: unknown }) => void) => {
      (tauriListeners.byEvent[event] ??= []).push(listener);
      return Promise.resolve(() => {
        const list = tauriListeners.byEvent[event] ?? [];
        const index = list.indexOf(listener);
        if (index >= 0) list.splice(index, 1);
      });
    },
  }),
}));

const hiddenDescriptor = Object.getOwnPropertyDescriptor(document, "hidden");

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  for (const event of Object.keys(tauriListeners.byEvent)) delete tauriListeners.byEvent[event];
  if (hiddenDescriptor) Object.defineProperty(document, "hidden", hiddenDescriptor);
  else delete (document as unknown as { hidden?: boolean }).hidden;
});

const opened: OpenedPlayback = {
  playbackId: "pb-1",
  windowId: "viewer-1",
  generation: 1,
  entryId: "e-1",
  name: "demo.mp4",
  state: "loading",
  film: { items: [], currentIndex: 0 },
};

const basePlayerState: PlayerState = {
  phase: "loading",
  positionMs: 0,
  durationMs: 0,
  variantId: "original",
  variants: [],
  rate: "R1_0",
  volume: 100,
  muted: false,
  tracks: [],
};

function playbackPort(overrides: Partial<PlaybackPort> = {}): PlaybackPort {
  return {
    open: vi.fn(async () => opened),
    control: vi.fn(async () => opened),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 1, height: 1 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
    release: vi.fn(),
    ...overrides,
  } as PlaybackPort;
}

function playerPort(listeners: Array<(event: PlayerEvent) => void>): PlayerPort {
  return {
    getInitialState: () => basePlayerState,
    seek: vi.fn(async ({ positionMs }) => ({ positionMs })),
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
    switchVariant: vi.fn(async ({ variantId }) => ({ variantId })),
    selectTrack: vi.fn(async ({ trackId }) => ({ trackId: trackId ?? undefined })),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: vi.fn(async () => opened),
    listExternalPlayers: vi.fn(async () => []),
    launchExternal: vi.fn(async () => ({ launched: true })),
    subscribePlayerEvents: vi.fn((_key, listener) => {
      listeners.push(listener);
      return () => {
        const index = listeners.indexOf(listener);
        if (index >= 0) listeners.splice(index, 1);
      };
    }),
  };
}

function fireReopen(attempt: number, poster: string | null) {
  for (const listener of tauriListeners.byEvent["viewer:reopen"] ?? []) {
    listener({ payload: { attempt, poster } });
  }
}

describe("VWR-B17a instant player window poster and warm reopen", () => {
  it("vwr_b17a_viewer_main_renders_poster_cover_during_bootstrap_loading", async () => {
    const bootstrap = vi.fn<() => Promise<PlaybackBootstrapResult>>(
      () => new Promise<PlaybackBootstrapResult>(() => undefined),
    );
    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={playbackPort()}
        onCloseWindow={() => undefined}
        onStageReady={() => undefined}
        kindHint="player"
        initialAttempt={3}
        initialPoster="poster_ABC_123"
      />,
    );
    await act(async () => {
      await Promise.resolve();
    });

    const poster = document.querySelector(".mp-player-loading-cover img");
    expect(poster).toHaveAttribute(
      "src",
      "http://mypikpak-thumb.localhost/poster_ABC_123",
    );
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
  });

  it("vwr_b17a_player_page_keeps_initial_poster_until_first_frame", async () => {
    const listeners: Array<(event: PlayerEvent) => void> = [];
    render(
      <PlayerPage
        port={playbackPort()}
        playerPort={playerPort(listeners)}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
        initialPosterUrl="http://mypikpak-thumb.localhost/initial_poster_1"
      />,
    );
    await act(async () => {
      await Promise.resolve();
    });

    expect(document.querySelector(".mp-player-loading-cover img")).toHaveAttribute(
      "src",
      "http://mypikpak-thumb.localhost/initial_poster_1",
    );

    // First frame: the cover leaves (and the poster with it) after its fade.
    act(() => {
      for (const listener of listeners) {
        listener({
          kind: "state",
          playbackId: "pb-1",
          windowId: "viewer-1",
          generation: 1,
          phase: "playing",
        });
      }
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 220));
    });
    expect(document.querySelector(".mp-player-loading-cover")).toBeNull();
  });

  it("vwr_b17a_hidden_warm_reopen_announces_ready_without_raf_stall", async () => {
    Object.defineProperty(document, "hidden", {
      configurable: true,
      get: () => true,
    });
    const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 1);
    const onStageReady = vi.fn();
    const bootstrap = vi.fn<() => Promise<PlaybackBootstrapResult>>(
      () => new Promise<PlaybackBootstrapResult>(() => undefined),
    );
    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={playbackPort()}
        onCloseWindow={() => undefined}
        onStageReady={onStageReady}
        kindHint="player"
        initialAttempt={1}
      />,
    );
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 10));
    });
    expect(onStageReady).toHaveBeenCalledWith(1);
    onStageReady.mockClear();

    // The host emits `viewer:reopen` with this open's attempt and poster token.
    act(() => {
      fireReopen(7, "warm_poster_42");
    });

    await waitFor(() => expect(onStageReady).toHaveBeenCalledWith(7));
    expect(raf).not.toHaveBeenCalled();
    expect(document.querySelector(".mp-player-loading-cover img")).toHaveAttribute(
      "src",
      "http://mypikpak-thumb.localhost/warm_poster_42",
    );
  });
});