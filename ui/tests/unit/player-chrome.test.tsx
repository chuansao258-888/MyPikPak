// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { Profiler } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  AUTO_HIDE_DELAY_MS,
  formatPlayerTime,
  PlayerPage,
  type PlayerEvent,
  type PlayerPort,
  type PlayerState,
} from "../../src/features/player";
import { SubtitleCandidateGroups } from "../../src/features/player/components/SubtitleCandidateGroups";
import type { OpenedPlayback, PlaybackEventDto, PlaybackPort } from "../../src/features/viewer";
import { zhCN } from "../../src/locales/zh-CN";
import { useSwitchPoster } from "../../src/features/player/hooks/useSwitchPoster";
import { ViewerBootstrapShell } from "../../src/ViewerBootstrapShell";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  delete document.documentElement.dataset.reducedMotion;
  delete document.documentElement.dataset.reducedTransparency;
});

function createChromePorts(overrides?: {
  category?: "image" | "video" | "audio";
  stateOverrides?: Partial<PlayerState>;
  omitInitialState?: boolean;
}) {
  const category = overrides?.category ?? "video";
  let playerListener: ((e: PlayerEvent) => void) | null = null;
  const opened: OpenedPlayback = {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: "e-1",
    name: category === "audio" ? "song.mp3" : category === "image" ? "pic.jpg" : "demo.mp4",
    state: "paused",
    film: {
      items: [
        { entryId: "e-1", name: "item-1", category },
        { entryId: "e-2", name: "item-2", category },
      ],
      currentIndex: 0,
    },
  };
  let currentState: PlayerState = {
    phase: "playing",
    positionMs: 120_000,
    durationMs: 600_000,
    variantId: "720p",
    variants: [
      { id: "original", label: "Original", selectable: true },
      { id: "720p", label: "P720", selectable: true },
      { id: "480p", label: "P480", selectable: true },
    ],
    rate: "R1_0",
    volume: 50,
    muted: false,
    tracks: [],
    ...overrides?.stateOverrides,
  };

  const playbackPort: PlaybackPort = {
    open: vi.fn(async () => opened),
    control: vi.fn(async ({ action }) => {
      const nextPhase = action === "pause" ? "paused" : action === "play" ? "playing" : currentState.phase;
      currentState = { ...currentState, phase: nextPhase };
      return { ...opened, state: nextPhase === "reconnecting" ? "loading" : nextPhase };
    }),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img-1", width: 800, height: 600 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb-1" })),
    release: vi.fn(),
  };

  const seekSpy = vi.fn(async ({ positionMs }) => ({ positionMs }));
  const playerPort: PlayerPort = {
    getInitialState: overrides?.omitInitialState ? undefined : () => currentState,
    seek: seekSpy,
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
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
  };

  return {
    opened,
    playbackPort,
    playerPort,
    seekSpy,
    emitPlayerEvent: (e: PlayerEvent) => playerListener?.(e),
  };
}

describe("M8b Player chrome, auto-hide, lifecycle, and state honesty", () => {
  it("shows the opened volume in the slider", async () => {
    const { opened, playbackPort, playerPort } = createChromePorts({ omitInitialState: true });
    render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={{ ...opened, volume: 37, muted: false }} />);
    fireEvent.click(screen.getByRole("button", { name: "播放设置" }));
    await waitFor(() => expect(within(screen.getByRole("tabpanel", { name: "声音" })).getByRole("slider", { name: "音量" })).toHaveValue("37"));
  });
  it("player opens for video and audio and not for images", async () => {
    for (const cat of ["video", "audio", "image"] as const) {
      const { opened, playbackPort, playerPort } = createChromePorts({ category: cat });
      render(
        <ViewerBootstrapShell
          bootstrap={async () => ({ expectedSessionId: "s1", opened })}
          port={playbackPort}
          playerPort={playerPort}
          onCloseWindow={vi.fn()}
        />,
      );
      if (cat === "video") {
        await waitFor(() => expect(screen.getByRole("main", { name: "视频播放器" })).toBeInTheDocument());
      } else if (cat === "audio") {
        await waitFor(() => expect(screen.getByRole("main", { name: "音频播放器" })).toBeInTheDocument());
      } else {
        await waitFor(() => expect(screen.getByRole("main", { name: "图片查看器" })).toBeInTheDocument());
      }
      cleanup();
    }
  });

  it("parent rerender neither closes nor resubscribes", () => {
    const { opened, playbackPort, playerPort } = createChromePorts();
    const { rerender } = render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
        onClose={() => undefined}
        onSessionChanged={() => undefined}
      />,
    );

    for (let i = 0; i < 5; i += 1) {
      rerender(
        <PlayerPage
          port={playbackPort}
          playerPort={playerPort}
          entryId="e-1"
          sessionId="s1"
          initialOpened={{ ...opened }}
          onClose={() => undefined}
          onSessionChanged={() => undefined}
        />,
      );
    }

    expect(playbackPort.close).not.toHaveBeenCalled();
    expect(playbackPort.subscribeEvents).toHaveBeenCalledTimes(1);
    expect(playerPort.subscribePlayerEvents).toHaveBeenCalledTimes(1);
  });

  it("no invented media state before the port reports it", () => {
    const { opened, playbackPort, playerPort } = createChromePorts({ omitInitialState: true });
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    const qualityBtn = screen.getByRole("button", { name: /画质/ });
    const rateBtn = screen.getByRole("button", { name: /倍速/ });
    expect(qualityBtn).toHaveTextContent("—");
    expect(qualityBtn).toBeDisabled();
    expect(rateBtn).toHaveTextContent("—");
    expect(rateBtn).toBeDisabled();

    fireEvent.click(screen.getByRole("button", { name: "播放设置" }));
    expect(within(screen.getByRole("tabpanel", { name: "声音" })).getByRole("slider", { name: "音量" })).toBeDisabled();
    expect(screen.getByRole("switch", { name: "静音" })).toBeDisabled();
  });

  it("controls hide after 2.5 s only when allowed", () => {
    vi.useFakeTimers();
    const scenarios = [
      { name: "playing idle hides", phase: "playing" as const, hover: false, focus: false, drag: false, menu: false, expectedHidden: true },
      { name: "paused stays visible", phase: "paused" as const, hover: false, focus: false, drag: false, menu: false, expectedHidden: false },
      { name: "hovered stays visible", phase: "playing" as const, hover: true, focus: false, drag: false, menu: false, expectedHidden: false },
      { name: "focused stays visible", phase: "playing" as const, hover: false, focus: true, drag: false, menu: false, expectedHidden: false },
      { name: "dragging stays visible", phase: "playing" as const, hover: false, focus: false, drag: true, menu: false, expectedHidden: false },
      { name: "menu open stays visible", phase: "playing" as const, hover: false, focus: false, drag: false, menu: true, expectedHidden: false },
    ];

    for (const sc of scenarios) {
      const { opened, playbackPort, playerPort } = createChromePorts({
        stateOverrides: { phase: sc.phase },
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
      const root = screen.getByRole("main");
      if (sc.hover) {
        fireEvent.pointerOver(screen.getByRole("button", { name: "暂停" }).closest(".mp-player-bottom-bar")!);
      }
      if (sc.focus) {
        fireEvent.focus(screen.getByRole("button", { name: "暂停" }));
      }
      if (sc.drag) {
        fireEvent.pointerDown(screen.getByRole("slider", { name: "播放进度" }));
      }
      if (sc.menu) {
        fireEvent.click(screen.getByRole("button", { name: /倍速/ }));
      }

      act(() => {
        vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS);
      });

      expect(root.classList.contains("mp-player-root--controls-hidden"), sc.name).toBe(sc.expectedHidden);
      cleanup();
    }
  });

  it("hidden controls are not focusable", () => {
    vi.useFakeTimers();
    const { opened, playbackPort, playerPort } = createChromePorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    act(() => {
      vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS);
    });

    const playBtn = screen.getByRole("button", { name: "暂停", hidden: true });
    expect(playBtn).toHaveAttribute("tabindex", "-1");
    expect(playBtn.closest("[inert]")).not.toBeNull();
  });

  it("pause shows controls", () => {
    vi.useFakeTimers();
    const { opened, playbackPort, playerPort, emitPlayerEvent } = createChromePorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    act(() => {
      vi.advanceTimersByTime(AUTO_HIDE_DELAY_MS);
    });
    const root = screen.getByRole("main");
    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(true);
    act(() => {
      emitPlayerEvent({ kind: "state", playbackId: "pb-1", windowId: "viewer-1", generation: 1, phase: "paused" });
    });
    expect(root.classList.contains("mp-player-root--controls-hidden")).toBe(false);
  });

  it("resume notice table", () => {
    vi.useFakeTimers();
    const { opened, playbackPort, playerPort, seekSpy } = createChromePorts({
      stateOverrides: { resumeFromMs: 198_000, durationMs: 600_000 },
    });
    render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />);
    const notice = screen.getByText("已从 3:18 继续播放").closest(".mp-player-resume-pill")!;
    fireEvent.mouseEnter(notice);
    act(() => { vi.advanceTimersByTime(8000); });
    expect(screen.getByText("已从 3:18 继续播放")).toBeInTheDocument();
    fireEvent.mouseLeave(notice);
    act(() => { vi.advanceTimersByTime(8000); });
    expect(screen.queryByText("已从 3:18 继续播放")).not.toBeInTheDocument();
    cleanup();
    const setup2 = createChromePorts({ stateOverrides: { resumeFromMs: 198_000, durationMs: 600_000 } });
    render(<PlayerPage port={setup2.playbackPort} playerPort={setup2.playerPort} entryId="e-1" sessionId="s1" initialOpened={setup2.opened} />);
    fireEvent.click(screen.getByRole("button", { name: "从头播放" }));
    expect(setup2.seekSpy).toHaveBeenCalledWith(expect.objectContaining({ positionMs: 0 }));
    expect(screen.queryByText("已从 3:18 继续播放")).not.toBeInTheDocument();
    expect(seekSpy).not.toHaveBeenCalled();
  });

  it("time format table", () => {
    expect(formatPlayerTime(0, 245_000)).toBe("0:00");
    expect(formatPlayerTime(198_000, 600_000)).toBe("3:18");
    expect(formatPlayerTime(198_000, 4_344_000)).toBe("0:03:18");
    expect(formatPlayerTime(4_344_000, 4_344_000)).toBe("1:12:24");
  });

  it("tick does not rerender the filmstrip", () => {
    const { opened, playbackPort, playerPort, emitPlayerEvent } = createChromePorts();
    let renderCount = 0;

    render(
      <Profiler
        id="player"
        onRender={() => {
          renderCount += 1;
        }}
      >
        <PlayerPage
          port={playbackPort}
          playerPort={playerPort}
          entryId="e-1"
          sessionId="s1"
          initialOpened={opened}
        />
      </Profiler>,
    );

    const thumbBtn = screen.getByRole("listitem", { name: "item-1" });
    let thumbRenderProbe = 0;
    const observer = new MutationObserver(() => {
      thumbRenderProbe += 1;
    });
    observer.observe(thumbBtn.parentElement!, { childList: true, subtree: true, attributes: true });

    const beforePlayerRenders = renderCount;
    act(() => {
      emitPlayerEvent({ kind: "tick", playbackId: "pb-1", windowId: "viewer-1", generation: 1, positionMs: 121_000 });
      emitPlayerEvent({ kind: "tick", playbackId: "pb-1", windowId: "viewer-1", generation: 1, positionMs: 122_000 });
    });

    observer.disconnect();
    expect(renderCount).toBeGreaterThan(beforePlayerRenders);
    expect(thumbRenderProbe).toBe(0);
    expect(screen.getByTestId("player-current-time")).toHaveTextContent("2:02");
  });

  it("VWR-B17 initial_open_shows_entry_poster_while_loading", async () => {
    const thumbnail = vi.fn<PlaybackPort["readThumbnail"]>(async () => ({ blobUrl: "blob:thumb" }));
    const { opened, playbackPort, playerPort } = createChromePorts({ stateOverrides: { phase: "loading" } });
    playbackPort.readThumbnail = thumbnail;
    render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />);

    await act(async () => await Promise.resolve());
    expect(thumbnail).toHaveBeenCalled();
    expect(document.querySelector(".mp-player-loading-cover img")).toHaveAttribute("src", "blob:thumb");
  });

  // VWR-B16 ownership rules apply to the initial-open poster too. PlayerPage
  // feeds `useSwitchPoster` the current entry only while phase is "loading"
  // (posterTarget), so the owned blob must be released when the session
  // starts (target → null) and on unmount while still loading.
  it("VWR-B17 initial_poster_released_on_unmount_and_after_start", async () => {
    const { opened, playbackPort } = createChromePorts({ stateOverrides: { phase: "loading" } });
    playbackPort.readThumbnail = vi.fn<PlaybackPort["readThumbnail"]>(
      async () => ({ blobUrl: "blob:initial-poster" }),
    );
    let loading = true;
    function InitialPosterProbe() {
      const url = useSwitchPoster({
        target: loading ? { targetEntryId: "e-1", seq: 0 } : null,
        port: playbackPort,
        sessionId: "s1",
        opened,
      });
      return <div data-testid="poster-url">{url ?? ""}</div>;
    }

    const view = render(<InitialPosterProbe />);
    await act(async () => await Promise.resolve());
    expect(screen.getByTestId("poster-url")).toHaveTextContent("blob:initial-poster");

    // Start (loading→started): PlayerPage drops the poster target, and the
    // owned URL is released exactly once.
    loading = false;
    await act(async () => {
      view.rerender(<InitialPosterProbe />);
    });
    expect(playbackPort.release).toHaveBeenCalledTimes(1);
    expect(playbackPort.release).toHaveBeenCalledWith("blob:initial-poster");
    (playbackPort.release as ReturnType<typeof vi.fn>).mockClear();

    // Unmount while still loading: the owned URL is released at teardown.
    loading = true;
    await act(async () => {
      view.rerender(<InitialPosterProbe />);
    });
    await act(async () => await Promise.resolve());
    expect(screen.getByTestId("poster-url")).toHaveTextContent("blob:initial-poster");
    act(() => view.unmount());
    expect(playbackPort.release).toHaveBeenCalledTimes(1);
    expect(playbackPort.release).toHaveBeenCalledWith("blob:initial-poster");
  });

  it("M8-R96c: loading cover does not read a thumbnail when there is no filmstrip item", async () => {
    const { opened, playbackPort, playerPort } = createChromePorts({ stateOverrides: { phase: "loading" } });
    opened.film.items = [];
    render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />);

    await act(async () => await Promise.resolve());
    expect(playbackPort.readThumbnail).not.toHaveBeenCalled();
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
  });

  it("reduced motion and reduced transparency", () => {
    document.documentElement.dataset.reducedMotion = "true";
    document.documentElement.dataset.reducedTransparency = "true";
    const { opened, playbackPort, playerPort } = createChromePorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    expect(document.documentElement.dataset.reducedMotion).toBe("true");
    expect(document.documentElement.dataset.reducedTransparency).toBe("true");
    expect(screen.getByRole("main")).toBeInTheDocument();
  });

  it("locale keys complete", () => {
    const keys = [
      "regionLabel", "audioRegionLabel", "play", "pause", "enterFullscreen", "exitFullscreen",
      "qualityTitle", "rateTitle", "tabSubtitle", "tabSound", "linkExpiredTitle", "linkExpiredDesc",
      "linkExpiredRetry", "qualityFallbackTitle", "qualityFallbackDesc", "qualityFallbackConfirm",
      "subtitleFailedTitle", "subtitleFailedDesc", "subtitleFailedConfirm", "externalDialogTitle",
      "restartFromBeginning",
    ] as const;
    for (const key of keys) {
      const val = zhCN.player[key];
      expect(typeof val === "string" && val.length > 0, `Missing zhCN.player.${key}`).toBe(true);
    }
    expect(Object.keys(zhCN.player.rateLabels)).toEqual(["R3_0", "R2_0", "R1_5", "R1_25", "R1_0", "R0_5"]);
    expect(Object.keys(zhCN.player.variantLabels)).toEqual(["Original", "P720", "P480"]);
  });

  it("LC-32 fitWindow runs on toggle and next video when size is known, hides when unknown, and off calls nothing", async () => {
    const { opened, playbackPort, playerPort } = createChromePorts();
    opened.film.items = [
      { entryId: "e-1", name: "item-1.mp4", category: "video", width: 1920, height: 1080 },
      { entryId: "e-2", name: "item-2.mp4", category: "video", width: 3840, height: 2160 },
      { entryId: "e-3", name: "item-3.mp4", category: "video", width: null, height: null },
    ];
    let emitPlayback: ((event: PlaybackEventDto) => void) | null = null;
    let keep = false;
    const fitWindow = vi.fn(async ({ width, height }) => ({ width, height }));
    playbackPort.fitWindow = fitWindow;
    playbackPort.subscribeEvents = vi.fn((_k, l) => {
      emitPlayback = l;
      return () => { emitPlayback = null; };
    });
    playbackPort.requestHostAction = vi.fn(async ({ action }) => {
      if (action === "keepLongEdge") {
        keep = !keep;
        emitPlayback?.({
          playbackId: opened.playbackId,
          windowId: opened.windowId,
          generation: opened.generation,
          kind: "keepLongEdge",
          keep,
        });
      }
      return { accepted: true, route: "viewer" as const };
    });
    playbackPort.control = vi.fn(async ({ action }) => {
      if (action === "step_next") {
        opened.film.currentIndex += 1;
        opened.generation += 1;
        opened.entryId = opened.film.items[opened.film.currentIndex]!.entryId;
      }
      return { ...opened, film: { ...opened.film } };
    });

    render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />);
    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
    fireEvent.click(screen.getByRole("menuitem", { name: zhCN.viewer.menuKeepLongEdge }));
    await waitFor(() => expect(fitWindow).toHaveBeenCalledTimes(1));
    expect(fitWindow).toHaveBeenLastCalledWith({
      key: { playbackId: "pb-1", windowId: "viewer-1", generation: 1 },
      width: 1920,
      height: 1080,
      expectedSessionId: "s1",
    });

    // Next video calls fitWindow again with the new video's dimensions.
    fireEvent.click(screen.getAllByRole("button", { name: "下一项" })[0]!);
    await waitFor(() => expect(fitWindow).toHaveBeenCalledTimes(2));
    expect(fitWindow).toHaveBeenLastCalledWith({
      key: { playbackId: "pb-1", windowId: "viewer-1", generation: 2 },
      width: 3840,
      height: 2160,
      expectedSessionId: "s1",
    });

    // Toggle off: fitWindow is not called again.
    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
    fireEvent.click(screen.getByRole("menuitem", { name: zhCN.viewer.menuKeepLongEdge }));
    await Promise.resolve();
    expect(fitWindow).toHaveBeenCalledTimes(2);

    // Step to video without known size: menu item is not offered.
    fireEvent.click(screen.getAllByRole("button", { name: "下一项" })[0]!);
    await waitFor(() => expect(playbackPort.control).toHaveBeenCalledTimes(2));
    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
    expect(screen.queryByRole("menuitem", { name: zhCN.viewer.menuKeepLongEdge })).not.toBeInTheDocument();
  });

  it("UI-2 anchors rate and quality menus above the bottom bar (clear of seek bar and duration)", async () => {
    const { opened, playbackPort, playerPort } = createChromePorts();
    const rectSpy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (this.classList.contains("mp-player-bottom-bar")) return new DOMRect(0, 600, 1200, 100);
      if (this.classList.contains("mp-player-rate-btn")) return new DOMRect(900, 650, 62, 36);
      if (this.classList.contains("mp-player-quality-btn")) return new DOMRect(830, 650, 62, 36);
      if (this.classList.contains("mp-player-popover")) return new DOMRect(800, 300, 180, 260);
      return new DOMRect(0, 0, 1200, 720);
    });
    try {
      render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />);
      fireEvent.click(screen.getByRole("button", { name: /倍速/ }));
      const rateMenu = await screen.findByRole("menu", { name: zhCN.player.rateTitle });
      const top = parseFloat(rateMenu.style.top || "0");
      expect(top + 260).toBeLessThanOrEqual(600);
    } finally {
      rectSpy.mockRestore();
    }
  });

  it("UI-3 hides empty embedded and sibling subtitle groups", () => {
    render(
      <SubtitleCandidateGroups
        data={{
          origin: "auto",
          groups: [
            { source: "embedded", items: [] },
            { source: "cloud", items: [] },
            { source: "server", items: [{ candidateId: "srv-1", label: "online.srt", lang: null, forced: false, selected: false, notice: null }] },
            { source: "local", items: [] },
          ],
        }}
        failedSelection={null}
        onSelect={vi.fn()}
        onPickSubtitle={vi.fn()}
        onRetryServerSubtitles={vi.fn()}
      />,
    );
    expect(screen.queryByRole("group", { name: "内嵌" })).not.toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "同目录" })).not.toBeInTheDocument();
    expect(screen.getByRole("group", { name: "字幕库" })).toBeInTheDocument();
    expect(screen.getByRole("group", { name: "本地文件" })).toBeInTheDocument();
  });

  it("UI-4 sound popover volume text follows the slider (0% when muted)", async () => {
    const { opened, playbackPort, playerPort } = createChromePorts({
      stateOverrides: { volume: 48, muted: true },
    });
    render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />);
    fireEvent.click(screen.getByRole("button", { name: "播放设置" }));
    const panel = await screen.findByRole("tabpanel", { name: "声音" });
    expect(within(panel).getByRole("slider", { name: "音量" })).toHaveValue("0");
    expect(within(panel).getByText("0%")).toBeInTheDocument();
    expect(within(panel).queryByText("48%")).not.toBeInTheDocument();
  });

  it("UI-69 a single item has no round buttons on the picture and both buttons in the bar are off", () => {
    const { opened, playbackPort, playerPort } = createChromePorts();
    opened.film.items.pop();
    render(<PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />);
    expect(document.querySelector(".mp-viewer-side-nav")).toBeNull();
    expect(screen.getByRole("button", { name: "上一项" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "下一项" })).toBeDisabled();
  });

  it("UI-5 player icon buttons share light overlay hover/active look with rate and quality", () => {
    const sharedControls = fs.readFileSync(
      path.resolve(import.meta.dirname, "../../src/components/styles/components/shared-controls.css"),
      "utf8",
    );
    const shell = fs.readFileSync(
      path.resolve(import.meta.dirname, "../../src/components/styles/components/shell.css"),
      "utf8",
    );
    expect(sharedControls).toMatch(/\.mp-icon-button--overlay\.mp-player-icon-btn:hover:not\(:disabled\)/);
    expect(sharedControls).toMatch(/\.mp-icon-button--overlay\.mp-viewer-icon-btn:hover:not\(:disabled\)/);
    expect(shell).toMatch(/\.mp-btn--overlay\.mp-btn--ghost:active:not\(:disabled\)/);
  });
});
