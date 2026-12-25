// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  PlayerPage,
  type PlayerEvent,
  type PlayerPort,
  type PlayerState,
} from "../../src/features/player";
import type { OpenedPlayback, PlaybackPort, PlaybackSessionKey } from "../../src/features/viewer";

afterEach(cleanup);

function createInputPorts(overrides?: {
  stateOverrides?: Partial<PlayerState>;
  seekImpl?: PlayerPort["seek"];
  withFullscreen?: boolean;
}) {
  let playerListener: ((e: PlayerEvent) => void) | null = null;
  const opened: OpenedPlayback = {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: "e-1",
    name: "demo.mp4",
    state: "paused",
    film: {
      items: [
        { entryId: "e-1", name: "item-1", category: "video" },
        { entryId: "e-2", name: "item-2", category: "video" },
      ],
      currentIndex: 0,
    },
  };
  let currentState: PlayerState = {
    phase: "playing",
    positionMs: 120_000,
    durationMs: 600_000,
    variantId: "720p",
    variants: [{ id: "720p", label: "P720", selectable: true }],
    rate: "R1_0",
    volume: 50,
    muted: false,
    fullscreen: false,
    tracks: [],
    ...overrides?.stateOverrides,
  };

  const playbackPort: PlaybackPort = {
    control: vi.fn(async ({ action }) => {
      const nextPhase = action === "pause" ? "paused" : action === "play" ? "playing" : currentState.phase;
      currentState = { ...currentState, phase: nextPhase };
      return { ...opened, state: nextPhase === "reconnecting" ? "loading" : nextPhase };
    }),
    close: vi.fn(async () => ({ closed: true as const })),
    closeWindow: vi.fn(async () => undefined),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img-1", width: 800, height: 600 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb-1" })),
  };

  const seekSpy = vi.fn(
    overrides?.seekImpl ??
      (async ({ positionMs }: { key: PlaybackSessionKey; positionMs: number; expectedSessionId: string }) => {
        currentState = { ...currentState, positionMs };
        return { positionMs };
      }),
  );
  const setVolumeSpy = vi.fn(async ({ volume, muted }: { volume: number; muted: boolean }) => {
    currentState = { ...currentState, volume, muted };
    return { volume, muted };
  });
  const setFullscreenSpy = vi.fn(async ({ fullscreen }: { fullscreen: boolean }) => {
    currentState = { ...currentState, fullscreen };
    return { fullscreen };
  });

  const playerPort: PlayerPort = {
    getInitialState: () => currentState,
    seek: seekSpy,
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: setVolumeSpy,
    switchVariant: vi.fn(async ({ variantId }) => ({ variantId })),
    selectTrack: vi.fn(async ({ trackId }) => ({ trackId: trackId ?? undefined })),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: vi.fn(async () => ({ ...opened, generation: 2 })),
    listExternalPlayers: vi.fn(async () => []),
    launchExternal: vi.fn(async () => ({ launched: true })),
    subscribePlayerEvents: vi.fn((_k, l) => {
      playerListener = l;
      return () => {
        playerListener = null;
      };
    }),
    ...(overrides?.withFullscreen ? { setFullscreen: setFullscreenSpy } : {}),
  };

  return {
    opened,
    playbackPort,
    playerPort,
    seekSpy,
    setVolumeSpy,
    setFullscreenSpy,
    emitPlayerEvent: (e: PlayerEvent) => playerListener?.(e),
  };
}

describe("M8b Player seek coalescing, keyboard, and fullscreen", () => {
  it("one seek in flight, last target wins", async () => {
    let resolveFirst!: (val: { positionMs: number }) => void;
    const seekCalls: number[] = [];
    const { opened, playbackPort, playerPort } = createInputPorts({
      seekImpl: ({ positionMs }) => {
        seekCalls.push(positionMs);
        if (seekCalls.length === 1) {
          return new Promise((r) => {
            resolveFirst = r;
          });
        }
        return Promise.resolve({ positionMs });
      },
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

    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "l" });
    fireEvent.keyDown(window, { key: "Home" });

    expect(seekCalls).toEqual([125_000]);
    await act(async () => {
      resolveFirst({ positionMs: 125_000 });
    });
    await waitFor(() => expect(seekCalls).toEqual([125_000, 0]));
  });

  it("clicking the video surface toggles play/pause", async () => {
    const { opened, playbackPort, playerPort, emitPlayerEvent } = createInputPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );
    const stage = document.querySelector(".mp-player-stage")!;

    fireEvent.click(stage);
    await waitFor(() =>
      expect(playbackPort.control).toHaveBeenCalledWith(expect.objectContaining({ action: "pause" })),
    );

    act(() => {
      emitPlayerEvent({ kind: "state", playbackId: "pb-1", windowId: "viewer-1", generation: 1, phase: "paused" });
    });
    fireEvent.click(stage);
    await waitFor(() =>
      expect(playbackPort.control).toHaveBeenCalledWith(expect.objectContaining({ action: "play" })),
    );
  });

  it("repeated arrow keys accumulate from pending seek target", async () => {
    let resolveFirst!: (val: { positionMs: number }) => void;
    const seekCalls: number[] = [];
    const { opened, playbackPort, playerPort } = createInputPorts({
      seekImpl: ({ positionMs }) => {
        seekCalls.push(positionMs);
        if (seekCalls.length === 1) {
          return new Promise((r) => {
            resolveFirst = r;
          });
        }
        return Promise.resolve({ positionMs });
      },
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

    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "ArrowRight" });

    expect(seekCalls).toEqual([125_000]);
    await act(async () => {
      resolveFirst({ positionMs: 125_000 });
    });
    await waitFor(() => expect(seekCalls).toEqual([125_000, 135_000]));
  });

  it("ticks ignored while seeking or dragging", async () => {
    let resolveSeek!: (val: { positionMs: number }) => void;
    const { opened, playbackPort, playerPort, emitPlayerEvent } = createInputPorts({
      seekImpl: () =>
        new Promise((r) => {
          resolveSeek = r;
        }),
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

    const slider = screen.getByRole("slider", { name: "播放进度" });
    fireEvent.pointerDown(slider, { target: { value: "200000" } });
    fireEvent.change(slider, { target: { value: "300000" } });

    act(() => {
      emitPlayerEvent({ kind: "tick", playbackId: "pb-1", windowId: "viewer-1", generation: 1, positionMs: 121_000 });
    });
    expect(screen.getByTestId("player-current-time")).toHaveTextContent("5:00");

    fireEvent.pointerUp(slider, { target: { value: "300000" } });
    act(() => {
      emitPlayerEvent({ kind: "tick", playbackId: "pb-1", windowId: "viewer-1", generation: 1, positionMs: 122_000 });
    });
    expect(screen.getByTestId("player-current-time")).toHaveTextContent("5:00");

    await act(async () => {
      resolveSeek({ positionMs: 300_000 });
    });
  });

  it("dragging sends one seek on release", () => {
    const { opened, playbackPort, playerPort, seekSpy } = createInputPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    const slider = screen.getByRole("slider", { name: "播放进度" });
    fireEvent.pointerDown(slider, { target: { value: "200000" } });
    fireEvent.change(slider, { target: { value: "250000" } });
    fireEvent.change(slider, { target: { value: "300000" } });
    expect(seekSpy).not.toHaveBeenCalled();

    fireEvent.pointerUp(slider, { target: { value: "300000" } });
    expect(seekSpy).toHaveBeenCalledTimes(1);
    expect(seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 300_000 }));
  });

  it("keyboard table", async () => {
    const cases: Array<{ key: string; check: (s: ReturnType<typeof createInputPorts>) => void }> = [
      { key: " ", check: (s) => expect(s.playbackPort.control).toHaveBeenCalledWith(expect.objectContaining({ action: "pause" })) },
      { key: "k", check: (s) => expect(s.playbackPort.control).toHaveBeenCalledWith(expect.objectContaining({ action: "pause" })) },
      { key: "ArrowLeft", check: (s) => expect(s.seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 115_000 })) },
      { key: "ArrowRight", check: (s) => expect(s.seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 125_000 })) },
      { key: "j", check: (s) => expect(s.seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 110_000 })) },
      { key: "l", check: (s) => expect(s.seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 130_000 })) },
      { key: "ArrowUp", check: (s) => expect(s.setVolumeSpy).toHaveBeenCalledWith(expect.objectContaining({ volume: 55, muted: false })) },
      { key: "ArrowDown", check: (s) => expect(s.setVolumeSpy).toHaveBeenCalledWith(expect.objectContaining({ volume: 45, muted: false })) },
      { key: "m", check: (s) => expect(s.setVolumeSpy).toHaveBeenCalledWith(expect.objectContaining({ volume: 50, muted: true })) },
      { key: "Home", check: (s) => expect(s.seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 0 })) },
      { key: "End", check: (s) => expect(s.seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 600_000 })) },
      {
        key: ",",
        check: (s) => {
          expect(s.playbackPort.control).not.toHaveBeenCalled();
          expect(s.seekSpy).not.toHaveBeenCalled();
        },
      },
      {
        key: ".",
        check: (s) => {
          expect(s.playbackPort.control).not.toHaveBeenCalled();
          expect(s.seekSpy).not.toHaveBeenCalled();
        },
      },
    ];

    for (const c of cases) {
      const setup = createInputPorts();
      render(
        <PlayerPage
          port={setup.playbackPort}
          playerPort={setup.playerPort}
          entryId="e-1"
          sessionId="s1"
          initialOpened={setup.opened}
        />,
      );
      fireEvent.keyDown(window, { key: c.key });
      await waitFor(() => c.check(setup));
      cleanup();
    }
  });

  it("Space and Enter on a focused button do not trigger play/pause", () => {
    const { opened, playbackPort, playerPort } = createInputPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    const nextBtn = screen.getAllByRole("button", { name: "下一项" })[0]!;
    nextBtn.focus();
    fireEvent.keyDown(nextBtn, { key: " " });
    fireEvent.keyDown(nextBtn, { key: "Enter" });
    expect(playbackPort.control).not.toHaveBeenCalledWith(expect.objectContaining({ action: "pause" }));
  });

  it("keys ignored while a menu or input is open", () => {
    const { opened, playbackPort, playerPort, seekSpy } = createInputPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    const slider = screen.getByRole("slider", { name: "播放进度" });
    fireEvent.keyDown(slider, { key: " " });
    expect(playbackPort.control).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: /倍速/ }));
    expect(screen.getByRole("menu", { name: "倍速播放" })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(seekSpy).not.toHaveBeenCalled();
  });

  it("fullscreen button, F key, Esc order, focus return, and hidden without port method", async () => {
    const noFs = createInputPorts({ withFullscreen: false });
    render(
      <PlayerPage
        port={noFs.playbackPort}
        playerPort={noFs.playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={noFs.opened}
      />,
    );
    expect(screen.queryByRole("button", { name: "全屏" })).not.toBeInTheDocument();
    cleanup();

    const { opened, playbackPort, playerPort, setFullscreenSpy } = createInputPorts({ withFullscreen: true });
    const onClose = vi.fn();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
        onClose={onClose}
      />,
    );

    const fsBtn = screen.getByRole("button", { name: "全屏" });
    await act(async () => { fireEvent.click(fsBtn); });
    await waitFor(() => expect(screen.getByRole("button", { name: "退出全屏" })).toBeInTheDocument(), { timeout: 3000 });

    await act(async () => { fireEvent.keyDown(window, { key: "Escape" }); });
    await waitFor(() => expect(screen.getByRole("button", { name: "全屏" })).toBeInTheDocument(), { timeout: 3000 });
    expect(setFullscreenSpy).toHaveBeenCalledWith(expect.objectContaining({ fullscreen: false }));
    expect(onClose).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(fsBtn);

    await act(async () => { fireEvent.keyDown(window, { key: "f" }); });
    await waitFor(() => expect(screen.getByRole("button", { name: "退出全屏" })).toBeInTheDocument(), { timeout: 3000 });

    await act(async () => { fireEvent.keyDown(window, { key: "Escape" }); });
    await waitFor(() => expect(screen.getByRole("button", { name: "全屏" })).toBeInTheDocument(), { timeout: 3000 });
    expect(onClose).not.toHaveBeenCalled();

    await act(async () => { fireEvent.keyDown(window, { key: "Escape" }); });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1), { timeout: 3000 });
  });

  it("UI-6 ArrowUp while muted unmutes and raises volume", async () => {
    const { opened, playbackPort, playerPort, setVolumeSpy } = createInputPorts({
      stateOverrides: { volume: 48, muted: true },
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
    await act(async () => { fireEvent.keyDown(window, { key: "ArrowUp" }); });
    expect(setVolumeSpy).toHaveBeenCalledWith(expect.objectContaining({ volume: 53, muted: false }));
  });
});
