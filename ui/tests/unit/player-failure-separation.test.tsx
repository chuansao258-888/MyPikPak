// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  PlayerPage,
  failureKindFromErrorCode as playerFailureKindFromErrorCode,
  type PlayerEvent,
  type PlayerPort,
  type PlayerState,
} from "../../src/features/player";
import { mapFailureKind, mapPlayerPhase } from "../../src/ipc/playerMappers";
import type { OpenedPlayback, PlaybackEventDto, PlaybackPort } from "../../src/features/viewer";

afterEach(cleanup);

const VIDEO = [{ entryId: "e-1", name: "clip.mp4", category: "video" as const }];

function opened(overrides?: Partial<OpenedPlayback>): OpenedPlayback {
  return {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: "e-1",
    name: "clip.mp4",
    state: "paused",
    film: { items: VIDEO, currentIndex: 0 },
    ...overrides,
  };
}

function playerState(overrides?: Partial<PlayerState>): PlayerState {
  return {
    phase: "paused",
    positionMs: 12_000,
    durationMs: 600_000,
    variantId: "720p",
    variants: [{ id: "720p", label: "P720", selectable: true }],
    rate: "R1_0",
    volume: 80,
    muted: false,
    tracks: [],
    ...overrides,
  };
}

function harness(stateOverrides?: Partial<PlayerState>, openedOverrides?: Partial<OpenedPlayback>) {
  const initialOpened = opened(openedOverrides);
  const state = playerState(stateOverrides);
  let emitPlayback: ((event: PlaybackEventDto) => void) | undefined;
  let emitPlayer: ((event: PlayerEvent) => void) | undefined;

  const playbackPort: PlaybackPort = {
    bootstrap: vi.fn(async () => ({
      expectedSessionId: "s-resynced",
      opened: opened({ generation: 3 }),
    })),
    control: vi.fn(async () => initialOpened),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn((_key, listener) => {
      emitPlayback = listener;
      return () => undefined;
    }),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 100, height: 100 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
    release: vi.fn(),
  } as unknown as PlaybackPort;

  const reconnectSpy = vi.fn(async () => ({
    ...initialOpened,
    generation: 2,
    state: "playing" as const,
    playerState: playerState({ phase: "playing" }),
  }));
  const refreshSpy = vi.fn(async () => ({
    ...initialOpened,
    generation: 2,
    state: "playing" as const,
    playerState: playerState({ phase: "playing" }),
  }));
  const seekSpy = vi.fn(async ({ positionMs }: { positionMs: number }) => ({ positionMs }));

  const playerPort: PlayerPort = {
    getInitialState: () => state,
    seek: seekSpy,
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
    switchVariant: vi.fn(async ({ variantId }) => ({ variantId })),
    selectTrack: vi.fn(async () => ({})),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: refreshSpy,
    reconnectStream: reconnectSpy,
    listExternalPlayers: vi.fn(async () => []),
    launchExternal: vi.fn(async () => ({ launched: true })),
    subscribePlayerEvents: vi.fn((_key, listener) => {
      emitPlayer = listener;
      return () => undefined;
    }),
  };

  const onSessionChanged = vi.fn();
  const utils = render(
    <PlayerPage
      port={playbackPort}
      playerPort={playerPort}
      entryId="e-1"
      sessionId="s1"
      initialOpened={initialOpened}
      onSessionChanged={onSessionChanged}
    />,
  );
  return {
    ...utils,
    initialOpened,
    playbackPort,
    playerPort,
    reconnectSpy,
    refreshSpy,
    seekSpy,
    onSessionChanged,
    emitPlayback: (event: PlaybackEventDto) => emitPlayback?.(event),
    emitPlayer: (event: PlayerEvent) => emitPlayer?.(event),
  };
}

describe("FB-12 failure separation", () => {
  it("network_failed card shows the network copy and Retry calls reconnect, not refreshStream", async () => {
    const h = harness({ phase: "failed", failureKind: "network_failed" });
    expect(screen.getByText("网络传输中断，播放暂停")).toBeInTheDocument();
    expect(screen.getByText("视频分片拉取超时或连接中断，可点击重试继续播放。")).toBeInTheDocument();
    expect(screen.queryByText("播放链接已失效")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(h.reconnectSpy).toHaveBeenCalledTimes(1));
    expect(h.refreshSpy).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.getByText("已恢复播放")).toBeInTheDocument());
  });

  it("link_expired keeps the refresh stream path", async () => {
    const h = harness({ phase: "failed", failureKind: "link_expired" });
    expect(screen.getByText("播放链接已失效")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "重新获取并播放" }));
    await waitFor(() => expect(h.refreshSpy).toHaveBeenCalledTimes(1));
    expect(h.reconnectSpy).not.toHaveBeenCalled();
  });

  it("never maps network_failed, drive_timeout or unknown to link_expired", async () => {
    for (const code of ["network_failed", "drive_timeout", undefined, "something_else"]) {
      expect(playerFailureKindFromErrorCode(code)).toBe("network_failed");
      const { unmount } = render(
        <PlayerPage
          port={{
            control: vi.fn(async () => opened()),
            close: vi.fn(async () => ({ closed: true as const })),
            requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
            subscribeEvents: vi.fn(() => () => undefined),
            readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 100, height: 100 })),
            readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
            release: vi.fn(),
          } as unknown as PlaybackPort}
          playerPort={{
            seek: vi.fn(async ({ positionMs }) => ({ positionMs })),
            setRate: vi.fn(async ({ rate }) => ({ rate })),
            setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
            switchVariant: vi.fn(async () => ({ variantId: "720p" })),
            selectTrack: vi.fn(async () => ({})),
            pickSubtitle: vi.fn(async () => null),
            refreshStream: vi.fn(async () => opened()),
            listExternalPlayers: vi.fn(async () => []),
            launchExternal: vi.fn(async () => ({ launched: true })),
          } as unknown as PlayerPort}
          entryId="e-1"
          sessionId="s1"
          initialOpened={opened({ state: "failed", errorCode: code })}
        />,
      );
      expect(screen.getByText("网络传输中断，播放暂停")).toBeInTheDocument();
      expect(screen.queryByText("播放链接已失效")).not.toBeInTheDocument();
      unmount();
    }
    expect(mapFailureKind("networkFailed")).toBe("network_failed");
    expect(mapFailureKind("linkExpired")).toBe("link_expired");
    expect(mapPlayerPhase({ failed: "networkFailed" })).toEqual({
      phase: "failed",
      failureKind: "network_failed",
    });
  });

  it("emits the network card when the player event reports networkFailed", async () => {
    const h = harness();
    act(() => {
      h.emitPlayer({
        kind: "failed",
        playbackId: "pb-1",
        windowId: "viewer-1",
        generation: 1,
        failureKind: "network_failed",
      });
    });
    expect(screen.getByText("网络传输中断，播放暂停")).toBeInTheDocument();
  });

  it("drops a stale_session error from a superseded generation silently", async () => {
    let rejectSeek!: (err: unknown) => void;
    const h = harness();
    h.seekSpy.mockReturnValueOnce(
      new Promise<{ positionMs: number }>((_resolve, reject) => {
        rejectSeek = reject;
      }) as Promise<{ positionMs: number }>,
    );

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(h.seekSpy).toHaveBeenCalledTimes(1));

    // A newer generation becomes active while the seek is still in flight.
    act(() => {
      h.emitPlayer({
        kind: "state",
        playbackId: "pb-1",
        windowId: "viewer-1",
        generation: 2,
        phase: "playing",
      });
    });

    await act(async () => {
      rejectSeek({ code: "stale_session" });
      await Promise.resolve();
    });

    expect(h.playbackPort.bootstrap).not.toHaveBeenCalled();
    expect(h.onSessionChanged).not.toHaveBeenCalled();
    expect(screen.queryByText("会话已刷新，请重试操作")).not.toBeInTheDocument();
    expect(document.querySelector(".mp-player-root")).not.toBeNull();
  });

  it("keeps the stage opaque in loading and failed and transparent only while playing", () => {
    for (const [statePhase, phase, expected] of [
      ["loading", "loading", "false"],
      ["failed", "failed", "false"],
      ["ended", "ended", "false"],
      ["paused", "paused", "true"],
      ["playing", "playing", "true"],
      ["buffering", "buffering", "true"],
      ["loading", "reconnecting", "true"],
    ] as const) {
      const { unmount } = harness(
        { phase, failureKind: phase === "failed" ? "network_failed" : undefined },
        { state: statePhase, errorCode: phase === "failed" ? "network_failed" : undefined },
      );
      expect(document.querySelector(".mp-player-root")?.getAttribute("data-video-transparent")).toBe(expected);
      unmount();
    }
  });
});
