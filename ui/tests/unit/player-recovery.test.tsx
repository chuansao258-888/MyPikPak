// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerPage, type PlayerEvent, type PlayerPort, type PlayerState } from "../../src/features/player";
import { usePlayerSession } from "../../src/features/player/hooks/usePlayerSession";
import type { OpenedPlayback, PlaybackEventDto, PlaybackPort } from "../../src/features/viewer";

afterEach(cleanup);

function createRecoveryPorts(opts?: {
  stateOverrides?: Partial<PlayerState>;
  bootstrap?: PlaybackPort["bootstrap"];
}) {
  const opened: OpenedPlayback = {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: "e-1",
    name: "clip.mp4",
    state: "paused",
    film: { items: [{ entryId: "e-1", name: "clip.mp4", category: "video" }], currentIndex: 0 },
  };
  const state: PlayerState = {
    phase: "paused",
    positionMs: 145_000,
    durationMs: 600_000,
    variantId: "720p",
    variants: [
      { id: "original", label: "Original", selectable: true },
      { id: "720p", label: "P720", selectable: true },
    ],
    rate: "R1_0",
    volume: 80,
    muted: false,
    tracks: [],
    ...opts?.stateOverrides,
  };

  const playbackPort: PlaybackPort = {
    bootstrap: opts?.bootstrap,
    control: vi.fn(async () => opened),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 100, height: 100 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
  };

  const refreshSpy = vi.fn(async () => ({
    ...opened,
    generation: 2,
    state: "playing" as const,
    playerState: { ...state, phase: "playing" as const, failureKind: undefined },
  }));
  const seekSpy = vi.fn(async ({ positionMs }) => ({ positionMs }));

  const playerPort: PlayerPort = {
    getInitialState: () => state,
    seek: seekSpy,
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
    switchVariant: vi.fn(async () => ({ variantId: "720p", fellBack: true })),
    selectTrack: vi.fn(async () => ({})),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: refreshSpy,
    listExternalPlayers: vi.fn(async () => []),
    launchExternal: vi.fn(async () => ({ launched: true })),
  };

  return { opened, playbackPort, playerPort, refreshSpy, seekSpy };
}

describe("M8b Player recovery and stale session resync", () => {
  it("quality fallback card keeps position and returns", async () => {
    const { opened, playbackPort, playerPort } = createRecoveryPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /画质/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "原画" }));

    await waitFor(() => expect(screen.getByText("画质切换未成功")).toBeInTheDocument());
    expect(screen.getByTestId("player-current-time")).toHaveTextContent("2:25");

    fireEvent.click(screen.getByRole("button", { name: "继续原画质" }));
    expect(screen.queryByText("画质切换未成功")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /画质/ })).toHaveTextContent("720p");
  });

  it("link expired retry calls refreshStream once and adopts the new key", async () => {
    const { opened, playbackPort, playerPort, refreshSpy, seekSpy } = createRecoveryPorts({
      stateOverrides: { phase: "failed", failureKind: "link_expired" },
    });
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    expect(screen.getByText("播放链接已失效")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "重新获取并播放" }));

    await waitFor(() => expect(screen.getByText("已恢复播放")).toBeInTheDocument());
    expect(refreshSpy).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() =>
      expect(seekSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          key: { playbackId: "pb-1", windowId: "viewer-1", generation: 2 },
        }),
      ),
    );
  });

  it("stale session resyncs once", async () => {
    const bootstrapSpy = vi.fn(async () => ({
      expectedSessionId: "s-resynced",
      opened: {
        playbackId: "pb-1",
        windowId: "viewer-1",
        generation: 3,
        entryId: "e-1",
        name: "clip.mp4",
        state: "paused" as const,
        film: { items: [{ entryId: "e-1", name: "clip.mp4", category: "video" as const }], currentIndex: 0 },
      },
    }));
    const { opened, playbackPort, playerPort } = createRecoveryPorts({ bootstrap: bootstrapSpy });
    (playerPort.seek as ReturnType<typeof vi.fn>).mockRejectedValueOnce({ code: "stale_session" });

    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(bootstrapSpy).toHaveBeenCalledTimes(1));
    expect(screen.getByText("会话已刷新，请重试操作")).toBeInTheDocument();
  });

  it("stale session resets after a successful command and resyncs again", async () => {
    const bootstrapSpy = vi.fn(async () => ({
      expectedSessionId: "s-resynced",
      opened: {
        playbackId: "pb-1",
        windowId: "viewer-1",
        generation: 3,
        entryId: "e-1",
        name: "clip.mp4",
        state: "paused" as const,
        film: { items: [{ entryId: "e-1", name: "clip.mp4", category: "video" as const }], currentIndex: 0 },
      },
    }));
    const { opened, playbackPort, playerPort, seekSpy } = createRecoveryPorts({ bootstrap: bootstrapSpy });
    const onSessionChanged = vi.fn();
    seekSpy
      .mockRejectedValueOnce({ code: "stale_session" })
      .mockResolvedValueOnce({ positionMs: 150_000 })
      .mockRejectedValueOnce({ code: "stale_session" });

    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
        onSessionChanged={onSessionChanged}
      />,
    );

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(bootstrapSpy).toHaveBeenCalledTimes(1));

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(seekSpy).toHaveBeenCalledTimes(2));

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(bootstrapSpy).toHaveBeenCalledTimes(2));
    expect(onSessionChanged).not.toHaveBeenCalled();
  });

  it("phase comes only from player events", () => {
    for (const playbackFirst of [true, false]) {
      const { opened, playbackPort, playerPort } = createRecoveryPorts();
      let emitPlayback: ((e: PlaybackEventDto) => void) | undefined;
      let emitPlayer: ((e: PlayerEvent) => void) | undefined;
      playbackPort.subscribeEvents = vi.fn((_k, cb) => {
        emitPlayback = cb;
        return () => undefined;
      });
      playerPort.subscribePlayerEvents = vi.fn((_k, cb) => {
        emitPlayer = cb;
        return () => undefined;
      });

      const { result, unmount } = renderHook(() =>
        usePlayerSession({ port: playbackPort, playerPort, entryId: "e-1", sessionId: "s1", initialOpened: opened }),
      );
      const base = { playbackId: "pb-1", windowId: "viewer-1", generation: 1 };

      act(() => {
        if (playbackFirst) {
          emitPlayback?.({ ...base, kind: "state", state: "loading" });
          emitPlayer?.({ ...base, kind: "state", phase: "reconnecting" });
        } else {
          emitPlayer?.({ ...base, kind: "state", phase: "reconnecting" });
          emitPlayback?.({ ...base, kind: "state", state: "loading" });
        }
      });
      expect(result.current.playerState.phase).toBe("reconnecting");

      act(() => {
        if (playbackFirst) {
          emitPlayback?.({ ...base, kind: "failed", state: "failed" });
          emitPlayer?.({ ...base, kind: "failed", failureKind: "link_expired" });
        } else {
          emitPlayer?.({ ...base, kind: "failed", failureKind: "link_expired" });
          emitPlayback?.({ ...base, kind: "failed", state: "failed" });
        }
      });
      expect(result.current.playerState.phase).toBe("failed");
      expect(result.current.playerState.failureKind).toBe("link_expired");

      act(() => {
        emitPlayback?.({ ...base, generation: 2, kind: "keepLongEdge", keep: true });
      });
      expect(result.current.keepLongEdge).toBe(true);
      expect(result.current.currentKey?.generation).toBe(2);
      unmount();
    }
  });
});
