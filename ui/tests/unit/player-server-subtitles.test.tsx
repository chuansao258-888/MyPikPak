// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerPage, type PlayerPort, type PlayerState } from "../../src/features/player";
import type { OpenedPlayback, PlaybackPort } from "../../src/features/viewer";

afterEach(cleanup);

type ServerPort = Pick<PlayerPort, "listServerSubtitles" | "loadServerSubtitle">;

function renderPlayer(server: ServerPort) {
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
    positionMs: 0,
    durationMs: 60_000,
    variantId: "original",
    variants: [{ id: "original", label: "Original", selectable: true }],
    rate: "R1_0",
    volume: 80,
    muted: false,
    tracks: [],
  };
  const playbackPort: PlaybackPort = {
    control: vi.fn(async () => opened),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 1, height: 1 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
  };
  const playerPort: PlayerPort = {
    getInitialState: () => state,
    seek: vi.fn(async ({ positionMs }) => ({ positionMs })),
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
    switchVariant: vi.fn(async ({ variantId }) => ({ variantId })),
    selectTrack: vi.fn(async ({ trackId }) => ({ trackId: trackId ?? undefined })),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: vi.fn(async () => opened),
    listExternalPlayers: vi.fn(async () => []),
    launchExternal: vi.fn(async () => ({ launched: true })),
    ...server,
  };
  render(
    <PlayerPage port={playbackPort} playerPort={playerPort} entryId="e-1" sessionId="s1" initialOpened={opened} />,
  );
  return { playerPort };
}

const openSubtitleTab = () => fireEvent.click(screen.getByRole("button", { name: /^字幕/ }));

describe("player server subtitle section", () => {
  it("queries only once the tab opens, shows name and ext, and loads a selected match once", async () => {
    const list = vi.fn(async () => [{ matchId: "match-1", name: "movie.chs", ext: "ass" }]);
    const load = vi.fn(async () => ({ grantId: "sub-1", fileName: "movie.chs.ass", trackId: "sub-1" }));
    const { playerPort } = renderPlayer({ listServerSubtitles: list, loadServerSubtitle: load });
    expect(list).not.toHaveBeenCalled();

    openSubtitleTab();
    const item = await screen.findByRole("button", { name: /movie\.chs\s*ass/ });
    expect(list).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "选择本地字幕" })).toBeInTheDocument();

    fireEvent.click(item);
    expect(await screen.findByRole("radio", { name: "movie.chs.ass" })).toBeChecked();
    expect(load).toHaveBeenCalledWith(
      expect.objectContaining({ matchId: "match-1", expectedSessionId: "s1" }),
    );

    await waitFor(() => expect(item).toBeEnabled());
    fireEvent.click(item);
    await waitFor(() =>
      expect(playerPort.selectTrack).toHaveBeenCalledWith(
        expect.objectContaining({ kind: "subtitle", trackId: "sub-1" }),
      ),
    );
    expect(load).toHaveBeenCalledTimes(1);
    expect(list).toHaveBeenCalledTimes(1);
  });

  it("shows the empty state and keeps the local picker", async () => {
    renderPlayer({ listServerSubtitles: vi.fn(async () => []) });
    openSubtitleTab();
    expect(await screen.findByText("没有匹配到字幕")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "选择本地字幕" })).toBeInTheDocument();
  });

  it("offers a retry after a failed query", async () => {
    const list = vi
      .fn<NonNullable<PlayerPort["listServerSubtitles"]>>()
      .mockRejectedValueOnce({ code: "network_failed" })
      .mockResolvedValueOnce([{ matchId: "match-2", name: "second", ext: "srt" }]);
    renderPlayer({ listServerSubtitles: list });
    openSubtitleTab();
    fireEvent.click(await screen.findByRole("button", { name: "重试" }));
    expect(await screen.findByRole("button", { name: /second/ })).toBeInTheDocument();
  });

  it("hides the section when the capability is disabled or the port lacks it", async () => {
    const list = vi.fn(async () => {
      throw { code: "unsupported_capability" };
    });
    renderPlayer({ listServerSubtitles: list });
    openSubtitleTab();
    await waitFor(() => expect(screen.queryByText("在线匹配字幕")).not.toBeInTheDocument());
    expect(list).toHaveBeenCalledTimes(1);
    cleanup();

    renderPlayer({});
    openSubtitleTab();
    expect(screen.queryByText("在线匹配字幕")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "选择本地字幕" })).toBeInTheDocument();
  });

  it("reports a failed load with the subtitle failure dialog", async () => {
    renderPlayer({
      listServerSubtitles: vi.fn(async () => [{ matchId: "match-1", name: "broken", ext: "srt" }]),
      loadServerSubtitle: vi.fn(async () => {
        throw { code: "subtitle_unavailable" };
      }),
    });
    openSubtitleTab();
    fireEvent.click(await screen.findByRole("button", { name: /broken/ }));
    expect(await screen.findByText("无法读取所选字幕")).toBeInTheDocument();
  });
});
