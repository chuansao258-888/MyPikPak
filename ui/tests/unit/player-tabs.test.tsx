// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerPage, type ExternalPlayer, type PlayerPort, type PlayerState } from "../../src/features/player";
import type { OpenedPlayback, PlaybackPort } from "../../src/features/viewer";

afterEach(cleanup);

function createTabsTestPorts(opts?: {
  stateOverrides?: Partial<PlayerState>;
  externalPlayers?: ExternalPlayer[];
  pickSubtitleImpl?: PlayerPort["pickSubtitle"];
}) {
  const opened: OpenedPlayback = {
    playbackId: "pb-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: "e-1",
    name: "movie.mp4",
    state: "paused",
    film: { items: [{ entryId: "e-1", name: "movie.mp4", category: "video" }], currentIndex: 0 },
  };
  const state: PlayerState = {
    phase: "paused",
    positionMs: 30_000,
    durationMs: 300_000,
    variantId: "720p",
    variants: [
      { id: "original", label: "Original", selectable: false },
      { id: "720p", label: "P720", selectable: true },
      { id: "480p", label: "P480", selectable: true },
    ],
    rate: "R1_0",
    volume: 80,
    muted: false,
    tracks: [
      { trackId: "sub-1", kind: "subtitle", label: "内置中文字幕", embedded: true },
      { trackId: "aud-1", kind: "audio", label: "音轨 1", embedded: true },
    ],
    subtitleTrackId: "sub-1",
    audioTrackId: "aud-1",
    ...opts?.stateOverrides,
  };

  const playbackPort: PlaybackPort = {
    control: vi.fn(async () => opened),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 100, height: 100 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
  };

  const setRateSpy = vi.fn(async ({ rate }) => ({ rate }));
  const launchExternalSpy = vi.fn(async () => ({ launched: true }));
  const switchVariantSpy = vi.fn(async ({ variantId }) => ({ variantId }));

  const playerPort: PlayerPort = {
    getInitialState: () => state,
    seek: vi.fn(async ({ positionMs }) => ({ positionMs })),
    setRate: setRateSpy,
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
    switchVariant: switchVariantSpy,
    selectTrack: vi.fn(async ({ trackId }) => ({ trackId: trackId ?? undefined })),
    pickSubtitle: vi.fn(opts?.pickSubtitleImpl ?? (async () => null)),
    refreshStream: vi.fn(async () => opened),
    listExternalPlayers: vi.fn(async () => opts?.externalPlayers ?? []),
    launchExternal: launchExternalSpy,
  };

  return { opened, playbackPort, playerPort, setRateSpy, launchExternalSpy, switchVariantSpy };
}

describe("M8b Player menus, tabs, and external launcher", () => {
  it("quality menu lists offered variants and disables unselectable", () => {
    const { opened, playbackPort, playerPort, switchVariantSpy } = createTabsTestPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    const trigger = screen.getByRole("button", { name: /画质/ });
    fireEvent.click(trigger);

    const origItem = screen.getByRole("menuitemradio", { name: "原画" });
    const p720Item = screen.getByRole("menuitemradio", { name: "720p" });
    const p480Item = screen.getByRole("menuitemradio", { name: "480p" });

    expect(origItem).toBeDisabled();
    expect(p720Item).toHaveAttribute("aria-checked", "true");
    expect(p480Item).toBeEnabled();

    fireEvent.click(origItem);
    expect(switchVariantSpy).not.toHaveBeenCalled();

    fireEvent.click(p480Item);
    expect(switchVariantSpy).toHaveBeenCalledWith(expect.objectContaining({ variantId: "480p" }));
    expect(document.activeElement).toBe(trigger);
  });

  it("rate menu has exactly six entries and sends enum", () => {
    const { opened, playbackPort, playerPort, setRateSpy } = createTabsTestPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    const trigger = screen.getByRole("button", { name: /倍速/ });
    fireEvent.click(trigger);

    const items = screen.getAllByRole("menuitemradio");
    expect(items).toHaveLength(6);
    expect(items.map((el) => el.textContent?.trim())).toEqual(["3.0×", "2.0×", "1.5×", "1.25×", "1.0×", "0.5×"]);

    fireEvent.click(screen.getByRole("menuitemradio", { name: "1.5×" }));
    expect(setRateSpy).toHaveBeenCalledWith(expect.objectContaining({ rate: "R1_5" }));
    expect(document.activeElement).toBe(trigger);
  });

  it("subtitle failure keeps previous selection", async () => {
    const { opened, playbackPort, playerPort } = createTabsTestPorts({
      pickSubtitleImpl: async () => {
        throw { code: "subtitle_unavailable" };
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

    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    expect(screen.getByRole("radio", { name: "内置中文字幕" })).toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "选择本地字幕" }));
    await waitFor(() => expect(screen.getByText("无法读取所选字幕")).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "返回播放" }));
    expect(screen.queryByText("无法读取所选字幕")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    expect(screen.getByRole("radio", { name: "内置中文字幕" })).toBeChecked();
  });

  it("subtitle failure closes settings popover", async () => {
    const { opened, playbackPort, playerPort } = createTabsTestPorts({
      pickSubtitleImpl: async () => {
        throw { code: "subtitle_unavailable" };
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

    fireEvent.click(screen.getByRole("button", { name: "字幕" }));
    expect(screen.getByRole("dialog", { name: "播放设置" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "选择本地字幕" }));
    await waitFor(() => expect(screen.getByText("无法读取所选字幕")).toBeInTheDocument());
    expect(screen.queryByRole("dialog", { name: "播放设置" })).not.toBeInTheDocument();
  });

  it("sound tab hides tracks when fewer than two", () => {
    const { opened, playbackPort, playerPort } = createTabsTestPorts();
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "播放设置" }));
    const tabs = screen.getAllByRole("tab");
    expect(tabs.map((t) => t.textContent)).toEqual(["字幕", "声音"]);
    expect(screen.queryByRole("radiogroup", { name: "音轨" })).not.toBeInTheDocument();
    cleanup();

    const setup2 = createTabsTestPorts({
      stateOverrides: {
        tracks: [
          { trackId: "aud-1", kind: "audio", label: "中文", embedded: true },
          { trackId: "aud-2", kind: "audio", label: "English", embedded: true },
        ],
      },
    });
    render(
      <PlayerPage
        port={setup2.playbackPort}
        playerPort={setup2.playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={setup2.opened}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "播放设置" }));
    expect(screen.getByRole("radiogroup", { name: "音轨" })).toBeInTheDocument();
  });

  it("external entry hidden when list is empty", async () => {
    const { opened, playbackPort, playerPort } = createTabsTestPorts({ externalPlayers: [] });
    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s1"
        initialOpened={opened}
      />,
    );
    await waitFor(() => expect(playerPort.listExternalPlayers).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole("button", { name: "外部播放器" })).not.toBeInTheDocument();
  });

  it("external confirm cancels with no call", async () => {
    const { opened, playbackPort, playerPort, launchExternalSpy } = createTabsTestPorts({
      externalPlayers: [{ id: "vlc", name: "VLC" }],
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

    const extBtn = await screen.findByRole("button", { name: "外部播放器" });
    fireEvent.click(extBtn);
    expect(screen.getByRole("dialog", { name: "使用外部播放器" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "使用外部播放器" })).not.toBeInTheDocument());
    expect(launchExternalSpy).not.toHaveBeenCalled();
  });
});
