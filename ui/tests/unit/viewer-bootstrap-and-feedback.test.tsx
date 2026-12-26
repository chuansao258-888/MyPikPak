// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, renderHook, screen, within, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ViewerBootstrapShell } from "../../src/ViewerBootstrapShell";
import { useWorkspaceFeedback } from "../../src/app/hooks/useWorkspaceFeedback";
import type { OpenedPlayback, PlaybackPort } from "../../src/features/viewer";
import type { DrivePort } from "../../src/features/files";
import type { WorkspaceFeedbackEvent, WorkspacePlaybackPort } from "../../src/ipc/playbackAdapter";

afterEach(cleanup);

describe("ViewerBootstrapShell", () => {
  it("renders ViewerPage with initialOpened without calling port.open()", async () => {
    const openSpy = vi.fn();
    const port: PlaybackPort = {
      open: openSpy,
      control: vi.fn(),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(),
      subscribeEvents: vi.fn(() => () => undefined),
      readImage: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/1", width: 800, height: 600 })),
      readThumbnail: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/t1" })),
      release: vi.fn(),
    };

    render(
      <ViewerBootstrapShell
        bootstrap={async () => ({
          expectedSessionId: "sess-1",
          opened: {
            playbackId: "pb-1",
            windowId: "viewer-1",
            generation: 1,
            entryId: "e-1",
            name: "photo.jpg",
            state: "ready",
            film: { items: [{ entryId: "e-1", name: "photo.jpg", category: "image" }], currentIndex: 0 },
          },
        })}
        port={port}
        onCloseWindow={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    expect(openSpy).not.toHaveBeenCalled();
  });

  it("renders closed-state card with one close button on the card and no retry loop on session_changed/stale_session", async () => {
    const onCloseWindow = vi.fn();
    const bootstrap = vi.fn(async () => {
      throw { code: "session_changed" };
    });

    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={{} as PlaybackPort}
        onCloseWindow={onCloseWindow}
      />,
    );

    await waitFor(() => expect(screen.getByText("查看会话已关闭")).toBeInTheDocument());
    expect(bootstrap).toHaveBeenCalledTimes(1);
    const closeBtn = within(screen.getByRole("alert")).getByRole("button", { name: "关闭窗口" });
    fireEvent.click(closeBtn);
    expect(onCloseWindow).toHaveBeenCalledTimes(1);
  });

  it("hides unpermitted menu items based on bootstrap capabilities (VI-03)", async () => {
    const port: PlaybackPort = {
      control: vi.fn(),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
      subscribeEvents: vi.fn(() => () => undefined),
      readImage: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/1", width: 800, height: 600 })),
      readThumbnail: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/t1" })),
      release: vi.fn(),
    };

    render(
      <ViewerBootstrapShell
        bootstrap={async () => ({
          expectedSessionId: "sess-1",
          capabilities: {
            share: true,
            star: false,
            details: false,
            download: false,
            move: false,
            copy: false,
            rename: false,
            trash: false,
            keepLongEdge: true,
          },
          opened: {
            playbackId: "pb-1",
            windowId: "viewer-1",
            generation: 1,
            entryId: "e-1",
            name: "photo.jpg",
            state: "ready",
            film: { items: [{ entryId: "e-1", name: "photo.jpg", category: "image" }], currentIndex: 0 },
          },
        })}
        port={port}
        onCloseWindow={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));

    expect(screen.getByRole("menuitem", { name: "分享" })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "窗口尺寸 · 保持较长边" })).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: "移到回收站" })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: "重命名" })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: "加星标" })).toBeNull();
  });

  it("resyncs stale_session through bootstrap once and closes on a second stale_session in a row (VI-02)", async () => {
    const onCloseWindow = vi.fn();
    const openSpy = vi.fn();
    const bootstrap = vi
      .fn()
      .mockResolvedValueOnce({
        expectedSessionId: "sess-1",
        opened: {
          playbackId: "pb-1",
          windowId: "viewer-1",
          generation: 1,
          entryId: "e-1",
          name: "a.jpg",
          state: "ready" as const,
          film: {
            items: [
              { entryId: "e-1", name: "a.jpg", category: "image" as const },
              { entryId: "e-2", name: "b.jpg", category: "image" as const },
            ],
            currentIndex: 0,
          },
        },
      })
      .mockResolvedValueOnce({
        expectedSessionId: "sess-1",
        opened: {
          playbackId: "pb-1",
          windowId: "viewer-1",
          generation: 2,
          entryId: "e-1",
          name: "a.jpg",
          state: "ready" as const,
          film: {
            items: [
              { entryId: "e-1", name: "a.jpg", category: "image" as const },
              { entryId: "e-2", name: "b.jpg", category: "image" as const },
            ],
            currentIndex: 0,
          },
        },
      });

    const control = vi.fn().mockRejectedValue({ code: "stale_session" });
    const port: PlaybackPort = {
      open: openSpy,
      bootstrap,
      control,
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(),
      subscribeEvents: vi.fn(() => () => undefined),
      readImage: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/1", width: 800, height: 600 })),
      readThumbnail: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/t1" })),
      release: vi.fn(),
    };

    render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={port}
        onCloseWindow={onCloseWindow}
      />,
    );

    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(bootstrap).toHaveBeenCalledTimes(2));
    expect(openSpy).not.toHaveBeenCalled();

    // Second stale_session in a row -> closed-state card, no loop
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("查看会话已关闭")).toBeInTheDocument());
    expect(bootstrap).toHaveBeenCalledTimes(2);
    fireEvent.click(within(screen.getByRole("alert")).getByRole("button", { name: "关闭窗口" }));
    expect(onCloseWindow).toHaveBeenCalledTimes(1);
  });

  it("handles subscribeEvents errors: notice on generic error and resync on stale_session (VI-05)", async () => {
    let eventErrorCb: ((err: unknown) => void) | undefined;
    const bootstrap = vi
      .fn()
      .mockResolvedValueOnce({
        expectedSessionId: "sess-1",
        opened: {
          playbackId: "pb-1",
          windowId: "viewer-1",
          generation: 1,
          entryId: "e-1",
          name: "a.jpg",
          state: "ready" as const,
          film: { items: [{ entryId: "e-1", name: "a.jpg", category: "image" as const }], currentIndex: 0 },
        },
      })
      .mockResolvedValueOnce({
        expectedSessionId: "sess-1",
        opened: {
          playbackId: "pb-1",
          windowId: "viewer-1",
          generation: 2,
          entryId: "e-1",
          name: "a.jpg",
          state: "ready" as const,
          film: { items: [{ entryId: "e-1", name: "a.jpg", category: "image" as const }], currentIndex: 0 },
        },
      });

    const port: PlaybackPort = {
      bootstrap,
      control: vi.fn(),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(),
      subscribeEvents: vi.fn((_key, _cb, onError) => {
        eventErrorCb = onError;
        return () => undefined;
      }),
      readImage: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/1", width: 800, height: 600 })),
      readThumbnail: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/t1" })),
      release: vi.fn(),
    };

    render(<ViewerBootstrapShell bootstrap={bootstrap} port={port} onCloseWindow={vi.fn()} />);
    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    await waitFor(() => expect(eventErrorCb).toBeTypeOf("function"));

    await act(async () => {
      eventErrorCb?.({ code: "ipc_failed" });
    });
    expect(await screen.findByText("播放事件连接中断")).toBeInTheDocument();
    expect(bootstrap).toHaveBeenCalledTimes(1);

    await act(async () => {
      eventErrorCb?.({ code: "stale_session" });
    });
    await waitFor(() => expect(bootstrap).toHaveBeenCalledTimes(2));
  });
});

describe("useWorkspaceFeedback", () => {
  it("dispatches host_action_requested for every action via getEntry to existing flows and handles missing entry + session cleanup", async () => {
    let listener: ((evt: WorkspaceFeedbackEvent) => void) | null = null;
    const unsub = vi.fn();
    const workspacePlayback: WorkspacePlaybackPort = {
      openMedia: vi.fn(async () => {
        throw { code: "media_unavailable" };
      }),
      openDefaultApp: vi.fn(async () => ({ opened: true })),
      subscribeFeedback: vi.fn((_sid, cb) => {
        listener = cb;
        return unsub;
      }),
    };

    const getEntry = vi.fn(async ({ entryId }: { entryId: string }) => {
      if (entryId === "missing") throw { code: "not_found" };
      return {
        id: entryId,
        name: "photo.jpg",
        kind: "file" as const,
        category: "image" as const,
        sizeBytes: 1024,
        modifiedAt: null,
        starred: false,
        locationPath: [],
      };
    });

    const drivePort = { getEntry } as unknown as DrivePort;
    const setActivePage = vi.fn();
    const onShare = vi.fn();
    const onDownload = vi.fn();
    const publishFeedback = vi.fn();
    const onSessionChanged = vi.fn();
    const activeSessionIdRef = { current: "s-1" as string | null };

    const { result, rerender } = renderHook(
      ({ sid }) =>
        useWorkspaceFeedback({
          sessionId: sid,
          activeSessionIdRef,
          workspacePlayback,
          drivePort,
          setActivePage,
          onShare,
          onDownload,
          publishFeedback,
          onSessionChanged,
        }),
      { initialProps: { sid: "s-1" } },
    );

    // media_unavailable from history triggers notice + historyReloadToken bump
    await act(async () => {
      await result.current.openMediaEntry("e-1", true);
    });
    expect(publishFeedback).toHaveBeenCalledWith("媒体不可用或已被删除", "alert");
    expect(result.current.historyReloadToken).toBe(1);

    // share & download open existing workspace flows
    await act(async () => {
      listener!({ workspaceWindowId: "workspace", expectedSessionId: "s-1", kind: "host_action_requested", action: "share", entryId: "e-1" });
    });
    await waitFor(() => expect(onShare).toHaveBeenCalledTimes(1));

    await act(async () => {
      listener!({ workspaceWindowId: "workspace", expectedSessionId: "s-1", kind: "host_action_requested", action: "downloadToDevice", entryId: "e-1" });
    });
    await waitFor(() => expect(onDownload).toHaveBeenCalledTimes(1));

    // R58-D: openDefaultApp goes straight to the workspace command, no getEntry.
    await act(async () => {
      listener!({ workspaceWindowId: "workspace", expectedSessionId: "s-1", kind: "host_action_requested", action: "openDefaultApp", entryId: "e-1" });
    });
    await waitFor(() =>
      expect(workspacePlayback.openDefaultApp).toHaveBeenCalledWith({
        entryId: "e-1",
        expectedSessionId: "s-1",
      }),
    );
    expect(getEntry).toHaveBeenCalledTimes(2);

    // details/move/copy/rename/trash/star route to files with hostActionRequest
    const actionPairs = [
      ["showDetails", "details"],
      ["move", "move"],
      ["copy", "copy"],
      ["rename", "rename"],
      ["moveToTrash", "trash"],
      ["star", "star"],
    ] as const;
    for (const [ipcAction, uiAction] of actionPairs) {
      await act(async () => {
        listener!({ workspaceWindowId: "workspace", expectedSessionId: "s-1", kind: "host_action_requested", action: ipcAction, entryId: "e-1" });
      });
      await waitFor(() => expect(result.current.hostActionRequest?.action).toBe(uiAction));
    }

    // missing entry -> notice
    await act(async () => {
      listener!({ workspaceWindowId: "workspace", expectedSessionId: "s-1", kind: "host_action_requested", action: "showDetails", entryId: "missing" });
    });
    await waitFor(() => expect(publishFeedback).toHaveBeenCalledWith("找不到该文件或已被删除", "alert"));

    // session change unsubscribes and clears hostActionRequest
    activeSessionIdRef.current = "s-2";
    rerender({ sid: "s-2" });
    expect(unsub).toHaveBeenCalledTimes(1);
    expect(result.current.hostActionRequest).toBeNull();
  });

  it("coalesces duplicate opens, keeps only the last rapid entry, and toasts an open timeout", async () => {
    const openMedia = vi.fn(async () => ({
      playbackId: "p-1", windowId: "viewer-1", generation: 1, entryId: "image-3",
      state: "playing" as const, film: { items: [], currentIndex: 0, truncated: false }, resumeFromMs: null,
    }));
    const workspacePlayback: WorkspacePlaybackPort = {
      openMedia,
      openDefaultApp: vi.fn(async () => ({ opened: true })),
      subscribeFeedback: vi.fn(() => () => undefined),
    };
    const publishFeedback = vi.fn();
    const activeSessionIdRef = { current: "s-1" as string | null };
    const { result } = renderHook(() => useWorkspaceFeedback({
      sessionId: "s-1", activeSessionIdRef, workspacePlayback,
      drivePort: {} as DrivePort, setActivePage: vi.fn(), onShare: vi.fn(), onDownload: vi.fn(),
      publishFeedback, onSessionChanged: vi.fn(),
    }));

    await act(async () => {
      await Promise.all([
        result.current.openMediaEntry("image-1"),
        result.current.openMediaEntry("image-2"),
        result.current.openMediaEntry("image-3"),
      ]);
    });
    expect(openMedia).toHaveBeenCalledExactlyOnceWith({ entryId: "image-3", expectedSessionId: "s-1" });

    const first = result.current.openMediaEntry("image-3");
    const duplicate = result.current.openMediaEntry("image-3");
    expect(duplicate).toBe(first);
    await act(async () => { await first; });
    expect(openMedia).toHaveBeenCalledTimes(2);

    openMedia.mockRejectedValueOnce({ code: "playback_open_timeout" });
    await act(async () => { await result.current.openMediaEntry("image-4"); });
    expect(publishFeedback).toHaveBeenCalledWith("打开超时，请重试", "alert");
  });

  // VWR-B02: repeated clicks coalesce, the newest click owns the open, and an
  // older request that finishes last cannot displace it.
  function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
      resolve = res;
      reject = rej;
    });
    return { promise, resolve, reject };
  }

  const openedPlayback = (entryId: string, windowId: string): OpenedPlayback => ({
    playbackId: `p-${entryId}`,
    windowId,
    generation: 1,
    entryId,
    state: "playing",
    film: { items: [], currentIndex: 0, truncated: false },
    resumeFromMs: null,
  });

  function renderOpenHook(
    impl: (input: { entryId: string; expectedSessionId: string }) => Promise<OpenedPlayback>,
  ) {
    const openMedia = vi.fn(impl);
    const publishFeedback = vi.fn();
    const workspacePlayback: WorkspacePlaybackPort = {
      openMedia,
      openDefaultApp: vi.fn(async () => ({ opened: true })),
      subscribeFeedback: vi.fn(() => () => undefined),
    };
    const { result } = renderHook(() => useWorkspaceFeedback({
      sessionId: "s-1",
      activeSessionIdRef: { current: "s-1" as string | null },
      workspacePlayback,
      drivePort: {} as DrivePort,
      setActivePage: vi.fn(),
      onShare: vi.fn(),
      onDownload: vi.fn(),
      publishFeedback,
      onSessionChanged: vi.fn(),
    }));
    return { result, openMedia, publishFeedback };
  }

  it("VWR-B02: a duplicate click on the pending entry reuses it, and an older open that completes last is not shown", async () => {
    const older = deferred<OpenedPlayback>();
    const newer = deferred<OpenedPlayback>();
    const { result, openMedia, publishFeedback } = renderOpenHook((input) =>
      input.entryId === "entry-a" ? older.promise : newer.promise,
    );

    let olderSettled!: Promise<void>;
    await act(async () => {
      olderSettled = result.current.openMediaEntry("entry-a");
    });
    // A second click on the same entry while its open is pending is one open.
    await act(async () => {
      expect(result.current.openMediaEntry("entry-a")).toBe(olderSettled);
    });
    expect(openMedia).toHaveBeenCalledTimes(1);

    // A click on a different entry takes ownership.
    let newerSettled!: Promise<void>;
    await act(async () => {
      newerSettled = result.current.openMediaEntry("entry-b");
    });
    expect(openMedia).toHaveBeenCalledTimes(2);
    expect(openMedia).toHaveBeenNthCalledWith(2, { entryId: "entry-b", expectedSessionId: "s-1" });

    // The newer entry answers first, so it is the one that gets a viewer.
    await act(async () => {
      newer.resolve(openedPlayback("entry-b", "viewer-2"));
      await newerSettled;
    });

    // The older request completes last: nothing about it may be presented.
    await act(async () => {
      older.resolve(openedPlayback("entry-a", "viewer-1"));
      await olderSettled;
    });
    expect(publishFeedback).not.toHaveBeenCalled();
    expect(openMedia).toHaveBeenCalledTimes(2);

    // The slot belongs to no stale request: the next click opens again.
    const reopened = renderOpenHook(async () => openedPlayback("entry-a", "viewer-3"));
    await act(async () => {
      await reopened.result.current.openMediaEntry("entry-a");
    });
    expect(reopened.openMedia).toHaveBeenCalledTimes(1);
    expect(reopened.publishFeedback).not.toHaveBeenCalled();
  });

  it("VWR-B02: an older open that fails after a newer one succeeded raises no notice", async () => {
    const older = deferred<OpenedPlayback>();
    const newer = deferred<OpenedPlayback>();
    const { result, openMedia, publishFeedback } = renderOpenHook((input) =>
      input.entryId === "entry-a" ? older.promise : newer.promise,
    );

    let olderSettled!: Promise<void>;
    let newerSettled!: Promise<void>;
    await act(async () => {
      olderSettled = result.current.openMediaEntry("entry-a");
    });
    await act(async () => {
      newerSettled = result.current.openMediaEntry("entry-b");
    });
    await act(async () => {
      newer.resolve(openedPlayback("entry-b", "viewer-2"));
      await newerSettled;
    });
    // The desktop closes the superseded session and reports it as stale.
    await act(async () => {
      older.reject({ code: "stale_request" });
      await olderSettled;
    });

    expect(publishFeedback).not.toHaveBeenCalled();
    expect(openMedia).toHaveBeenCalledTimes(2);
  });

  it("handles subscribeFeedback errors without swallowing them (VI-05)", async () => {
    let feedbackErrorCb: ((err: unknown) => void) | undefined;
    const workspacePlayback: WorkspacePlaybackPort = {
      openMedia: vi.fn(),
      openDefaultApp: vi.fn(async () => ({ opened: true })),
      subscribeFeedback: vi.fn((_sid, _cb, onError) => {
        feedbackErrorCb = onError;
        return () => undefined;
      }),
    };
    const publishFeedback = vi.fn();
    const onSessionChanged = vi.fn();
    const activeSessionIdRef = { current: "s-1" as string | null };

    renderHook(() =>
      useWorkspaceFeedback({
        sessionId: "s-1",
        activeSessionIdRef,
        workspacePlayback,
        drivePort: {} as DrivePort,
        setActivePage: vi.fn(),
        onShare: vi.fn(),
        onDownload: vi.fn(),
        publishFeedback,
        onSessionChanged,
      }),
    );

    act(() => {
      feedbackErrorCb?.({ code: "ipc_failed" });
    });
    expect(publishFeedback).toHaveBeenCalledWith("工作区联动通道异常", "alert");

    act(() => {
      feedbackErrorCb?.({ code: "session_changed" });
    });
    expect(onSessionChanged).toHaveBeenCalledWith({ code: "session_changed" }, "s-1");
  });

  it("applies transparent root class only for video/audio and keeps image root opaque (M8-R83)", async () => {
    const port: PlaybackPort = {
      control: vi.fn(),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
      subscribeEvents: vi.fn(() => () => undefined),
      readImage: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/1", width: 800, height: 600 })),
      readThumbnail: vi.fn(async () => ({ blobUrl: "http://mypikpak-media.localhost/t1" })),
      release: vi.fn(),
    };

    const { unmount } = render(
      <ViewerBootstrapShell
        bootstrap={async () => ({
          expectedSessionId: "sess-1",
          opened: {
            playbackId: "pb-img",
            windowId: "viewer-1",
            generation: 1,
            entryId: "e-img",
            name: "photo.jpg",
            state: "ready",
            film: { items: [{ entryId: "e-img", name: "photo.jpg", category: "image" }], currentIndex: 0 },
          },
        })}
        port={port}
        onCloseWindow={vi.fn()}
      />,
    );
    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    expect(document.documentElement.classList.contains("mp-player-transparent")).toBe(false);
    unmount();

    const { unmount: unmountVideo } = render(
      <ViewerBootstrapShell
        bootstrap={async () => ({
          expectedSessionId: "sess-2",
          opened: {
            playbackId: "pb-vid",
            windowId: "viewer-2",
            generation: 1,
            entryId: "e-vid",
            name: "movie.mp4",
            state: "playing",
            film: { items: [{ entryId: "e-vid", name: "movie.mp4", category: "video" }], currentIndex: 0 },
          },
        })}
        port={port}
        onCloseWindow={vi.fn()}
      />,
    );
    await waitFor(() =>
      expect(document.documentElement.classList.contains("mp-player-transparent")).toBe(true),
    );
    unmountVideo();
    expect(document.documentElement.classList.contains("mp-player-transparent")).toBe(false);
  });
});
