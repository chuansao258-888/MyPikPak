// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerLoadingCover } from "../../src/features/player/components/PlayerLoadingCover";
import type { PlaybackPort } from "../../src/features/viewer";

const key = { playbackId: "pb-1", windowId: "viewer-1", generation: 1 };
const video = { entryId: "video-1", name: "video.mp4", category: "video" as const };

function portFor(readThumbnail: PlaybackPort["readThumbnail"] = vi.fn(async () => ({ blobUrl: "blob:poster", byteSize: 42 }))) {
  return {
    readThumbnail,
    release: vi.fn(),
  } as unknown as PlaybackPort;
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("M8-R96 loading cover", () => {
  it("shows a decoded poster and loading status, then removes the cover after playing", async () => {
    const port = portFor();
    const { rerender } = render(
      <PlayerLoadingCover port={port} sessionId="s1" sessionKey={key} item={video} phase="loading" onReady={vi.fn()} />,
    );
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    await waitFor(() => expect(document.querySelector(".mp-player-loading-poster")).not.toBeNull());
    const poster = document.querySelector(".mp-player-loading-poster");
    fireEvent.load(poster!);
    vi.useFakeTimers();
    rerender(<PlayerLoadingCover port={port} sessionId="s1" sessionKey={key} item={video} phase="playing" onReady={vi.fn()} />);
    act(() => vi.advanceTimersByTime(160));
    expect(screen.queryByRole("status", { name: "正在加载" })).not.toBeInTheDocument();
  });

  it("shows only the loading indicator while buffering and does not request audio artwork", async () => {
    const port = portFor();
    const { rerender } = render(
      <PlayerLoadingCover port={port} sessionId="s1" sessionKey={key} item={video} phase="buffering" onReady={vi.fn()} />,
    );
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(document.querySelector(".mp-player-loading-poster")).toBeNull();
    rerender(
      <PlayerLoadingCover
        port={port}
        sessionId="s1"
        sessionKey={key}
        item={{ entryId: "audio-1", name: "song.mp3", category: "audio" }}
        phase="loading"
        onReady={vi.fn()}
      />,
    );
    await waitFor(() => expect(port.readThumbnail).toHaveBeenCalledTimes(1));
  });

  it("releases the poster URL when the entry changes and when unmounted", async () => {
    const port = portFor(vi.fn(async ({ entryId }: Parameters<PlaybackPort["readThumbnail"]>[0]) => ({ blobUrl: `blob:${entryId}`, byteSize: 42 })));
    const { rerender, unmount } = render(
      <PlayerLoadingCover port={port} sessionId="s1" sessionKey={key} item={video} phase="loading" onReady={vi.fn()} />,
    );
    await waitFor(() => expect(document.querySelector(".mp-player-loading-poster")).not.toBeNull());
    rerender(
      <PlayerLoadingCover
        port={port}
        sessionId="s1"
        sessionKey={{ ...key, generation: 2 }}
        item={{ ...video, entryId: "video-2" }}
        phase="loading"
        onReady={vi.fn()}
      />,
    );
    await waitFor(() => expect(port.release).toHaveBeenCalledWith("blob:video-1"));
    unmount();
    expect(port.release).toHaveBeenCalledWith("blob:video-2");
  });
});
