// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerPage, type PlayerEvent, type PlayerPort } from "../../src/features/player";
import { createDefaultPlayerState } from "../../src/features/player/state/reducer";
import type { PlayerState } from "../../src/features/player/state/types";
import type { OpenedPlayback, PlaybackEventDto, PlaybackPort } from "../../src/features/viewer";

const filmstripMock = vi.hoisted(() => ({
  lastSessionGeneration: null as number | null,
}));

vi.mock("../../src/features/viewer/components/Filmstrip", async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    Filmstrip: ({ sessionKey }: { sessionKey?: { generation: number } | null }) => {
      filmstripMock.lastSessionGeneration = sessionKey?.generation ?? null;
      return null;
    },
  };
});

afterEach(() => {
  cleanup();
  filmstripMock.lastSessionGeneration = null;
});

function openedWithGeneration(generation: number): OpenedPlayback {
  return {
    playbackId: "pb-1",
    windowId: "w-1",
    generation,
    entryId: "e-1",
    name: "v1.mp4",
    state: "paused",
    film: { items: [{ entryId: "e-1", name: "v1.mp4", category: "video" }], currentIndex: 0 },
  };
}

function harness() {
  const playerState: PlayerState = {
    ...createDefaultPlayerState("paused"),
    variantId: "720p",
    rate: "R1_0",
    volume: 80,
    positionMs: 120_000,
    durationMs: 600_000,
  };

  let emitPlayback: ((event: PlaybackEventDto) => void) | undefined;
  let emitPlaybackError: ((err: unknown) => void) | undefined;
  let emitPlayer: ((event: PlayerEvent) => void) | undefined;
  let emitPlayerError: ((err: unknown) => void) | undefined;

  const bootstrapSpy = vi.fn(async () => ({
    expectedSessionId: "s-resynced",
    opened: openedWithGeneration(3),
  }));
  const subscribeEvents = vi.fn(
    (_key: unknown, listener: (event: PlaybackEventDto) => void, onError?: (err: unknown) => void) => {
      emitPlayback = listener;
      emitPlaybackError = onError;
      return () => undefined;
    },
  );
  const subscribePlayerEvents = vi.fn(
    (_key: unknown, listener: (event: PlayerEvent) => void, onError?: (err: unknown) => void) => {
      emitPlayer = listener;
      emitPlayerError = onError;
      return () => undefined;
    },
  );
  const listExternalPlayers = vi.fn(async () => []);

  const port = {
    bootstrap: bootstrapSpy,
    control: vi.fn(async () => openedWithGeneration(1)),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents,
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 100, height: 100 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
    release: vi.fn(),
  } as unknown as PlaybackPort;

  const playerPort = {
    getInitialState: vi.fn(() => playerState),
    seek: vi.fn(async ({ positionMs }: { positionMs: number }) => ({ positionMs })),
    setRate: vi.fn(async ({ rate }: { rate: string }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }: { volume: number; muted: boolean }) => ({ volume, muted })),
    switchVariant: vi.fn(async ({ variantId }: { variantId: string }) => ({ variantId })),
    selectTrack: vi.fn(async () => ({})),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: vi.fn(async () => openedWithGeneration(1)),
    listExternalPlayers,
    launchExternal: vi.fn(async () => ({ launched: true })),
    subscribePlayerEvents,
  } as unknown as PlayerPort;

  render(
    <PlayerPage
      port={port}
      playerPort={playerPort}
      entryId="e-1"
      sessionId="s-1"
      initialOpened={openedWithGeneration(1)}
      initialPlayerState={playerState}
    />,
  );

  return {
    bootstrapSpy,
    subscribeEvents,
    subscribePlayerEvents,
    listExternalPlayers,
    emitPlayback: (event: PlaybackEventDto) => emitPlayback?.(event),
    emitPlaybackError: (err: unknown) => emitPlaybackError?.(err),
    emitPlayer: (event: PlayerEvent) => emitPlayer?.(event),
    emitPlayerError: (err: unknown) => emitPlayerError?.(err),
  };
}

describe("VWR-B20d player subscriptions across generation bumps", () => {
  it("vwr_b20d_player_does_not_resubscribe_or_resync_on_generation_bump", async () => {
    const h = harness();

    expect(h.subscribeEvents).toHaveBeenCalledTimes(1);
    expect(h.subscribePlayerEvents).toHaveBeenCalledTimes(1);
    expect(h.listExternalPlayers).toHaveBeenCalledTimes(1);

    act(() => {
      h.emitPlayer({ kind: "state", playbackId: "pb-1", windowId: "w-1", generation: 2, phase: "playing" });
    });
    await waitFor(() => expect(filmstripMock.lastSessionGeneration).toBe(2));

    expect(h.subscribeEvents).toHaveBeenCalledTimes(1);
    expect(h.subscribePlayerEvents).toHaveBeenCalledTimes(1);
    expect(h.listExternalPlayers).toHaveBeenCalledTimes(1);
    expect(h.bootstrapSpy).not.toHaveBeenCalled();
  });

  it("vwr_b20d_player_ignores_stale_error_for_superseded_generation", async () => {
    const h = harness();

    expect(h.subscribeEvents).toHaveBeenCalledTimes(1);
    expect(h.subscribePlayerEvents).toHaveBeenCalledTimes(1);

    // The active session advances to generation 2 while the existing
    // subscription (generation 1) is kept alive.
    act(() => {
      h.emitPlayer({ kind: "state", playbackId: "pb-1", windowId: "w-1", generation: 2, phase: "playing" });
    });
    await waitFor(() => expect(filmstripMock.lastSessionGeneration).toBe(2));
    expect(h.subscribeEvents).toHaveBeenCalledTimes(1);
    expect(h.subscribePlayerEvents).toHaveBeenCalledTimes(1);

    act(() => {
      h.emitPlaybackError({ code: "stale_session" });
    });
    act(() => {
      h.emitPlayerError({ code: "stale_session" });
    });

    expect(h.bootstrapSpy).not.toHaveBeenCalled();
    expect(screen.queryByText("会话已刷新，请重试操作")).not.toBeInTheDocument();
    expect(document.querySelector(".mp-player-root")).not.toBeNull();
  });
});