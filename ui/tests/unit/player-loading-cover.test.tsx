// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerPage, type PlayerEvent, type PlayerPort } from "../../src/features/player";
import { PlayerLoadingCover } from "../../src/features/player/components/PlayerLoadingCover";
import type { OpenedPlayback, PlaybackPort } from "../../src/features/viewer";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("M8-R96c loading cover", () => {
  it("shows a black cover, circular ring, and loading status without an image", () => {
    const { rerender } = render(
      <PlayerLoadingCover phase="loading" />,
    );
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover")).toHaveClass("mp-player-loading-cover--loading");
    expect(document.querySelector(".mp-player-loading-ring")).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover img")).toBeNull();
    vi.useFakeTimers();
    rerender(<PlayerLoadingCover phase="playing" />);
    act(() => vi.advanceTimersByTime(160));
    expect(screen.queryByRole("status", { name: "正在加载" })).not.toBeInTheDocument();
  });

  it("shows the same ring while buffering without the black loading class", () => {
    render(<PlayerLoadingCover phase="buffering" />);
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-ring")).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-cover")).not.toHaveClass("mp-player-loading-cover--loading");
  });

  it("M8-R96c/R98b F1 announces the hidden cover on the loading→started fade", () => {
    const onCoverHidden = vi.fn();
    const { rerender } = render(<PlayerLoadingCover phase="loading" onCoverHidden={onCoverHidden} />);
    expect(onCoverHidden).not.toHaveBeenCalled();
    rerender(<PlayerLoadingCover phase="playing" onCoverHidden={onCoverHidden} />);
    expect(onCoverHidden).toHaveBeenCalledTimes(1);
  });

  it("M8-R96c/R98b F1 emits nothing at mount when the session was already started", () => {
    // The `cover_hidden` mark belongs to the loading→started transition
    // only. A page mounted after the first restart never showed the cover,
    // so nothing is announced (M8-R96 A keeps the open result `Loading`
    // until that restart; there is no mount-time workaround any more).
    const onCoverHidden = vi.fn();
    render(<PlayerLoadingCover phase="playing" onCoverHidden={onCoverHidden} />);
    expect(onCoverHidden).not.toHaveBeenCalled();
    expect(screen.queryByRole("status", { name: "正在加载" })).not.toBeInTheDocument();
  });

  it("M8-R96c cover shows after a fallback reveal before the first frame", async () => {
    // M8-R98b F1: the bootstrap/open result reports `Loading` until the
    // player's first PLAYBACK_RESTART. The window revealed via the R98b-1
    // fallback therefore shows the black cover + ring, and the restart's
    // state event fades it away and announces `cover_hidden` exactly once.
    vi.useFakeTimers();
    const notifyCoverHidden = vi.fn();
    let playerListener: ((e: PlayerEvent) => void) | null = null;
    const opened: OpenedPlayback = {
      playbackId: "pb-1",
      windowId: "viewer-1",
      generation: 1,
      entryId: "e-1",
      name: "clip.mp4",
      state: "loading",
      film: {
        items: [{ entryId: "e-1", name: "clip.mp4", category: "video" }],
        currentIndex: 0,
      },
      resumeFromMs: null,
    };
    const playbackPort: PlaybackPort = {
      control: vi.fn(async () => opened),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
      subscribeEvents: vi.fn(() => () => undefined),
      readImage: vi.fn(async () => ({ blobUrl: "blob:img-1", width: 800, height: 600 })),
      readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb-1" })),
      release: vi.fn(),
    };
    const playerPort = {
      seek: vi.fn(async () => ({ positionMs: 0 })),
      setRate: vi.fn(async ({ rate }: { rate: string }) => ({ rate })),
      setVolume: vi.fn(async ({ volume, muted }: { volume: number; muted: boolean }) => ({ volume, muted })),
      switchVariant: vi.fn(async ({ variantId }: { variantId: string }) => ({ variantId })),
      selectTrack: vi.fn(async () => ({})),
      pickSubtitle: vi.fn(async () => null),
      refreshStream: vi.fn(async () => opened),
      listExternalPlayers: vi.fn(async () => []),
      launchExternal: vi.fn(async () => ({ launched: true })),
      notifyCoverHidden,
      subscribePlayerEvents: vi.fn((_k: unknown, l: (e: PlayerEvent) => void) => {
        playerListener = l;
        return () => {
          playerListener = null;
        };
      }),
    } as unknown as PlayerPort;

    render(
      <PlayerPage
        port={playbackPort}
        playerPort={playerPort}
        entryId="e-1"
        sessionId="s-1"
        initialOpened={opened}
        onClose={() => undefined}
        onSessionChanged={() => undefined}
      />,
    );
    // The fallback-revealed window shows the black cover with the ring.
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(notifyCoverHidden).not.toHaveBeenCalled();

    // The first PLAYBACK_RESTART arrives as the started state event.
    act(() => {
      playerListener?.({
        kind: "state",
        playbackId: "pb-1",
        windowId: "viewer-1",
        generation: 1,
        phase: "playing",
        positionMs: 0,
        durationMs: 600_000,
      });
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(screen.queryByRole("status", { name: "正在加载" })).not.toBeInTheDocument();
    expect(notifyCoverHidden).toHaveBeenCalledTimes(1);
  });
});
