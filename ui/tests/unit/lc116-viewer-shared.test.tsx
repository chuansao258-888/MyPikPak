import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useWorkspaceFeedback } from "../../src/app/hooks/useWorkspaceFeedback";
import type { DrivePort } from "../../src/features/files";
import { PlayerPage, type PlayerPort } from "../../src/features/player";
import { ViewerPage, resolveViewerControls, type OpenedPlayback, type PlaybackPort } from "../../src/features/viewer";
import type { WorkspaceFeedbackEvent, WorkspacePlaybackPort } from "../../src/ipc/playbackAdapter";

function makeOpened(category: "image" | "video"): OpenedPlayback {
  return {
    playbackId: "pb-shared-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: `shared:h1:${category}`,
    name: category === "image" ? "海湾清晨.jpg" : "灯塔远眺.mp4",
    state: category === "image" ? "ready" : "playing",
    shared: true,
    film: {
      items: [
        {
          entryId: `shared:h1:${category}`,
          name: category === "image" ? "海湾清晨.jpg" : "灯塔远眺.mp4",
          category,
          width: 1280,
          height: 720,
          sizeBytes: 4096,
        },
      ],
      currentIndex: 0,
      truncated: false,
    },
  };
}

function makePort(opened: OpenedPlayback, requestHostAction = vi.fn(async () => ({ accepted: true, route: "workspace" as const }))): PlaybackPort {
  return {
    open: vi.fn(async () => opened),
    control: vi.fn(async () => opened),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction,
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:shared", width: 1280, height: 720 })),
    readThumbnail: vi.fn(async () => ({ blobUrl: "blob:thumb" })),
  };
}

it("lc116 the viewer hides what needs an own file", async () => {
  const policy = resolveViewerControls(true, {
    share: true,
    star: true,
    details: true,
    download: true,
    move: true,
    copy: true,
    rename: true,
    trash: true,
    openDefaultApp: true,
    unpackTar: true,
    keepLongEdge: true,
  });
  expect(policy.showSaveShared).toBe(true);
  expect(policy.showDownloadButton).toBe(false);
  expect(policy.showExternalPlayer).toBe(false);
  expect(policy.capabilities.star).toBe(false);
  expect(policy.capabilities.trash).toBe(false);
  expect(policy.capabilities.download).toBe(false);
  expect(policy.capabilities.move).toBe(false);
  expect(policy.capabilities.details).toBe(false);
  expect(policy.capabilities.keepLongEdge).toBe(true);
  expect(policy.capabilities.saveShared).toBe(true);

  const imageOpened = makeOpened("image");
  const imageRequestHostAction = vi.fn(async () => ({ accepted: true, route: "workspace" as const }));
  const { unmount } = render(
    <ViewerPage
      port={makePort(imageOpened, imageRequestHostAction)}
      entryId={imageOpened.entryId}
      sessionId="session-1"
      initialOpened={imageOpened}
      shared
    />,
  );

  expect(await screen.findByRole("button", { name: "转存" })).toBeVisible();
  expect(screen.queryByRole("button", { name: "下载到设备" })).not.toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "转存" }));
  await waitFor(() => expect(imageRequestHostAction).toHaveBeenCalledWith(expect.objectContaining({
    action: "saveShared",
  })));

  fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
  const imageMenu = within(await screen.findByRole("menu", { name: "更多操作菜单" }));
  expect(imageMenu.queryByRole("menuitem", { name: /分享|星标|详细信息|下载|移动|复制|重命名|回收站/ })).not.toBeInTheDocument();
  expect(imageMenu.getByRole("menuitem", { name: /保持较长边/ })).toBeVisible();
  unmount();

  const videoOpened = makeOpened("video");
  const videoRequestHostAction = vi.fn(async () => ({ accepted: true, route: "workspace" as const }));
  const playerPort: PlayerPort = {
    seek: vi.fn(async ({ positionMs }) => ({ positionMs })),
    setRate: vi.fn(async ({ rate }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }) => ({ volume, muted })),
    switchVariant: vi.fn(async ({ variantId }) => ({ variantId })),
    selectTrack: vi.fn(async () => ({})),
    pickSubtitle: vi.fn(async () => null),
    listExternalPlayers: vi.fn(async () => [{ id: "vlc", name: "VLC" }]),
    launchExternal: vi.fn(async () => ({ launched: true })),
    refreshStream: vi.fn(async () => videoOpened),
    reconnectStream: vi.fn(async () => videoOpened),
  };

  render(
    <PlayerPage
      port={makePort(videoOpened, videoRequestHostAction)}
      playerPort={playerPort}
      entryId={videoOpened.entryId}
      sessionId="session-1"
      initialOpened={videoOpened}
      shared
    />,
  );

  expect(await screen.findByRole("button", { name: "转存" })).toBeVisible();
  expect(screen.queryByRole("button", { name: "外部播放器" })).not.toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "转存" }));
  await waitFor(() => expect(videoRequestHostAction).toHaveBeenCalledWith(expect.objectContaining({
    action: "saveShared",
  })));
});

it("lc116 saving from the viewer after the share was closed says so and stays", () => {
  let feedbackCb: ((event: WorkspaceFeedbackEvent) => void) | undefined;
  const workspacePlayback: WorkspacePlaybackPort = {
    openMedia: vi.fn(),
    openDefaultApp: vi.fn(async () => ({ opened: true })),
    subscribeFeedback: vi.fn((_sid, cb) => {
      feedbackCb = cb;
      return () => undefined;
    }),
  };
  const setActivePage = vi.fn();
  const publishFeedback = vi.fn();
  const activeSessionIdRef = { current: "s-1" as string | null };

  const { result, rerender } = renderHook(
    ({ externalShareOpen }: { externalShareOpen: boolean }) =>
      useWorkspaceFeedback({
        sessionId: "s-1",
        activeSessionIdRef,
        workspacePlayback,
        drivePort: {} as DrivePort,
        setActivePage,
        externalShareOpen,
        onShare: vi.fn(),
        onDownload: vi.fn(),
        publishFeedback,
        onSessionChanged: vi.fn(),
      }),
    { initialProps: { externalShareOpen: false } },
  );

  act(() => {
    feedbackCb?.({
      kind: "host_action_requested",
      expectedSessionId: "s-1",
      workspaceWindowId: "main",
      entryId: "shared:h1:pic",
      action: "saveShared",
    });
  });

  expect(setActivePage).not.toHaveBeenCalled();
  expect(result.current.saveSharedRequest).toBeNull();
  expect(publishFeedback).toHaveBeenCalledExactlyOnceWith(
    "这个分享已经关闭，请重新打开后再转存",
    "alert",
  );

  // When a share is open, the same event routes to the external share page.
  rerender({ externalShareOpen: true });
  act(() => {
    feedbackCb?.({
      kind: "host_action_requested",
      expectedSessionId: "s-1",
      workspaceWindowId: "main",
      entryId: "shared:h1:pic",
      action: "saveShared",
    });
  });

  expect(setActivePage).toHaveBeenCalledExactlyOnceWith("external");
  expect(result.current.saveSharedRequest).toMatchObject({ entryId: "shared:h1:pic" });
});
