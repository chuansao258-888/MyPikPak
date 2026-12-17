// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ViewerPage,
  type OpenedPlayback,
  type PlaybackEventDto,
  type PlaybackImageResult,
  type PlaybackPort,
  type PlaybackSessionKey,
  type PlaybackThumbnailResult,
} from "../../src/features/viewer";
import { useViewerBootstrapSync } from "../../src/features/viewer/hooks/useViewerBootstrapSync";
import { useViewerNavigation } from "../../src/features/viewer/hooks/useViewerNavigation";

afterEach(cleanup);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("VWR-B20 rapid prev/next stepping", () => {
  it("vwr_b20a_rapid_step_does_not_resubscribe_or_resync_on_generation_bump", async () => {
    const items = [
      { entryId: "e-1", name: "图1.jpg", category: "image" as const },
      { entryId: "e-2", name: "图2.jpg", category: "image" as const },
      { entryId: "e-3", name: "图3.jpg", category: "image" as const },
    ];
    let currentIndex = 0;
    let generation = 1;
    const makeOpened = (): OpenedPlayback => ({
      playbackId: "pb-1",
      windowId: "viewer",
      generation,
      entryId: items[currentIndex]!.entryId,
      name: items[currentIndex]!.name,
      state: "ready",
      film: { items, currentIndex },
    });

    const onErrorCallbacks: ((error: unknown) => void)[] = [];
    const open = vi.fn(async () => makeOpened());
    const port: PlaybackPort = {
      open,
      control: vi.fn(async (input) => {
        if (input.action === "step_next" && currentIndex < items.length - 1) {
          currentIndex += 1;
          generation += 1;
        }
        return makeOpened();
      }),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
      subscribeEvents: vi.fn((_key, _listener, onError) => {
        if (onError) onErrorCallbacks.push(onError);
        return () => undefined;
      }),
      readImage: vi.fn(async ({ key }) => ({
        blobUrl: `blob:full-${key.generation}`,
        width: 1000,
        height: 800,
      })),
      readThumbnail: vi.fn(async ({ entryId, large }) => ({
        blobUrl: `blob:${large ? "large" : "thumb"}-${entryId}`,
        byteSize: 64,
      })),
      release: vi.fn(),
    };

    render(<ViewerPage port={port} entryId="e-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("1 / 3")).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("2 / 3")).toBeInTheDocument());

    // One subscription for (playbackId, windowId); the generation bump does not re-subscribe.
    expect(port.subscribeEvents).toHaveBeenCalledTimes(1);
    expect(onErrorCallbacks).toHaveLength(1);

    // The backend reports the pre-step generation as stale after control advanced it.
    await act(async () => {
      onErrorCallbacks[0]!({ code: "stale_session" });
    });

    // The live session is newer, so no bootstrap/open resync and no closed card.
    expect(open).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("查看会话已关闭")).not.toBeInTheDocument();
    expect(screen.getByText("2 / 3")).toBeInTheDocument();
  });

  it("vwr_b20b_superseded_control_does_not_close_live_session", async () => {
    const items = [
      { entryId: "e-1", name: "图1.jpg", category: "image" as const },
      { entryId: "e-2", name: "图2.jpg", category: "image" as const },
    ];
    const openedRef = {
      current: {
        playbackId: "pb-1",
        windowId: "viewer",
        generation: 1,
        entryId: "e-1",
        state: "ready" as const,
        film: { items, currentIndex: 0 },
      } as OpenedPlayback | null,
    };
    const activeKeyRef = {
      current: { playbackId: "pb-1", windowId: "viewer", generation: 1 } as PlaybackSessionKey | null,
    };
    const activeEntryIdRef = { current: "e-1" };
    const mountedRef = { current: true };
    const activeSessionIdRef = { current: "s-1" };
    const stepInFlightRef = { current: false };
    const pendingStepDeltaRef = { current: 2 };
    const inFlightLandingIndexRef = { current: 0 };
    const openSeqRef = { current: 0 };
    const staleResyncAttemptedRef = { current: false };
    const closeKeyOnce = vi.fn();
    const syncOpened = vi.fn();
    const fetchImageForKey = vi.fn(async () => undefined);
    const controlResult = deferred<OpenedPlayback>();
    const portRef = {
      current: { control: vi.fn(() => controlResult.promise) } as unknown as PlaybackPort,
    };

    const { result } = renderHook(() =>
      useViewerNavigation({
        openedRef,
        activeKeyRef,
        activeEntryIdRef,
        mountedRef,
        activeSessionIdRef,
        stepInFlightRef,
        pendingStepDeltaRef,
        inFlightLandingIndexRef,
        openSeqRef,
        staleResyncAttemptedRef,
        portRef,
        closeKeyOnce,
        syncOpened,
        dispatchTransform: vi.fn(),
        setBoundary: vi.fn(),
        setRecovered: vi.fn(),
        setActionNotice: vi.fn(),
        setSessionClosedCode: vi.fn(),
        onSessionChanged: vi.fn(),
        resyncViaBootstrap: vi.fn(async () => undefined),
        fetchImageForKey,
      }),
    );

    await act(async () => {
      const controlPromise = result.current("step_next");
      // A bootstrap resync superseded this control while the session stayed mounted.
      openSeqRef.current += 1;
      controlResult.resolve({
        playbackId: "pb-1",
        windowId: "viewer",
        generation: 2,
        entryId: "e-2",
        state: "ready",
        film: { items, currentIndex: 1 },
      });
      await controlPromise;
    });

    // The result is dropped (a newer sequence owns the view) but the live session must survive.
    expect(closeKeyOnce).not.toHaveBeenCalled();
    expect(syncOpened).not.toHaveBeenCalled();
    expect(fetchImageForKey).not.toHaveBeenCalled();
    expect(pendingStepDeltaRef.current).toBe(0);
    expect(stepInFlightRef.current).toBe(false);
  });

  it("vwr_b20b_resync_updates_active_entry_id_before_image_fetch", async () => {
    const activeEntryIdRef = { current: "stale-entry" };
    const fetchedEntryIds: string[] = [];
    const fetchImageForKey = vi.fn(
      async (_key: PlaybackSessionKey, _reqSessionId: string, _markRecovery: boolean) => {
        fetchedEntryIds.push(activeEntryIdRef.current);
      },
    );
    const opened: OpenedPlayback = {
      playbackId: "pb-1",
      windowId: "viewer",
      generation: 7,
      entryId: "",
      name: "图2.jpg",
      state: "ready",
      film: {
        items: [{ entryId: "resynced-e2", name: "图2.jpg", category: "image" }],
        currentIndex: 0,
      },
    };
    const portRef = {
      current: {
        bootstrap: vi.fn(async () => ({ opened, expectedSessionId: "s-1" })),
      } as unknown as PlaybackPort,
    };
    const mountedRef = { current: true };
    const activeSessionIdRef = { current: "s-1" };
    const activeKeyRef = { current: null as PlaybackSessionKey | null };
    const openSeqRef = { current: 0 };
    const staleResyncAttemptedRef = { current: false };

    const { result } = renderHook(() =>
      useViewerBootstrapSync({
        portRef,
        mountedRef,
        activeSessionIdRef,
        activeKeyRef,
        activeEntryIdRef,
        openSeqRef,
        staleResyncAttemptedRef,
        closeKeyOnce: vi.fn(),
        fetchImageForKey,
        setOpened: vi.fn(),
        setLoadStatus: vi.fn(),
        setActionNotice: vi.fn(),
        setSessionClosedCode: vi.fn(),
        onSessionChanged: vi.fn(),
      }),
    );

    await act(async () => {
      await result.current.resyncViaBootstrap("s-1");
    });

    // activeEntryIdRef is updated from the bootstrap result before the image fetch runs.
    expect(fetchedEntryIds).toEqual(["resynced-e2"]);
    expect(activeEntryIdRef.current).toBe("resynced-e2");
    expect(fetchImageForKey).toHaveBeenCalledWith(
      { playbackId: "pb-1", windowId: "viewer", generation: 7 },
      "s-1",
      false,
    );
  });

  it("vwr_b20c_rapid_step_does_not_reissue_in_flight_thumbnails_or_prefetches", async () => {
    const items = Array.from({ length: 5 }, (_, idx) => ({
      entryId: `e-${idx + 1}`,
      name: `图${idx + 1}.jpg`,
      category: "image" as const,
      modifiedAt: "2026-11-01T00:00:00Z",
      sizeBytes: 1024,
    }));
    let currentIndex = 2;
    let generation = 1;
    const makeOpened = (): OpenedPlayback => ({
      playbackId: "pb-1",
      windowId: "viewer",
      generation,
      entryId: items[currentIndex]!.entryId,
      name: items[currentIndex]!.name,
      state: "ready",
      film: { items, currentIndex },
    });

    const listeners = new Set<(event: PlaybackEventDto) => void>();
    const prefetchRequests: Record<string, { resolve: (value: PlaybackImageResult) => void }[]> = {};
    const prefetchImage = vi.fn<NonNullable<PlaybackPort["prefetchImage"]>>(
      ({ entryId }) =>
        new Promise((resolve) => {
          (prefetchRequests[entryId] ??= []).push({ resolve });
        }),
    );

    const thumbRequests: { entryId: string; resolve: (value: PlaybackThumbnailResult) => void }[] = [];
    const readThumbnail = vi.fn<PlaybackPort["readThumbnail"]>((input) => {
      if (input.large) {
        return Promise.resolve({ blobUrl: `blob:large-${input.entryId}`, byteSize: 32 });
      }
      return new Promise((resolve) => {
        thumbRequests.push({ entryId: input.entryId, resolve });
      });
    });

    const readImage = vi.fn<PlaybackPort["readImage"]>(async ({ key }) => ({
      blobUrl: `blob:full-${key.generation}`,
      width: 1000,
      height: 800,
      byteSize: 1024,
    }));

    const port: PlaybackPort = {
      open: vi.fn(async () => makeOpened()),
      control: vi.fn(async (input) => {
        if (input.action === "step_next" && currentIndex < items.length - 1) {
          currentIndex += 1;
          generation += 1;
        }
        return makeOpened();
      }),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(async () => ({ accepted: true, route: "workspace" as const })),
      subscribeEvents: vi.fn((_key, listener) => {
        listeners.add(listener);
        return () => {
          listeners.delete(listener);
        };
      }),
      readImage,
      prefetchImage,
      readThumbnail,
      release: vi.fn(),
    };

    render(<ViewerPage port={port} entryId="e-3" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("3 / 5")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByText("1000 × 800")).toBeInTheDocument());

    // ±3 neighbours are downloading (3 concurrent) and every visible thumbnail is in flight.
    await waitFor(() =>
      expect(Object.keys(prefetchRequests).sort()).toEqual(["e-2", "e-4", "e-5"]),
    );
    await waitFor(() => expect(thumbRequests).toHaveLength(5));
    const thumbRequestsBefore = thumbRequests.length;
    const prefetchCallsFor = (entryId: string) =>
      prefetchImage.mock.calls.filter((call) => call[0]?.entryId === entryId).length;

    // A generation-only bump (the phase that used to retrigger both effects).
    await act(async () => {
      for (const listener of [...listeners]) {
        listener({ playbackId: "pb-1", windowId: "viewer", generation: 2, kind: "state", state: "ready" });
      }
      await new Promise((resolve) => window.setTimeout(resolve, 0));
    });

    // No duplicate thumbnail or prefetch IPCs for work that is already in flight.
    expect(thumbRequests).toHaveLength(thumbRequestsBefore);
    expect(prefetchCallsFor("e-2")).toBe(1);
    expect(prefetchCallsFor("e-4")).toBe(1);
    expect(prefetchCallsFor("e-5")).toBe(1);

    // A thumbnail requested at gen 1 and resolved at gen 2 is still accepted.
    const e2Thumb = thumbRequests.find((request) => request.entryId === "e-2");
    await act(async () => {
      e2Thumb!.resolve({ blobUrl: "blob:thumb-e2", byteSize: 64 });
    });
    await waitFor(() => {
      const images = Array.from(document.querySelectorAll(".mp-viewer-thumb-img img"));
      expect(images.some((img) => img.getAttribute("src") === "blob:thumb-e2")).toBe(true);
    });

    // A non-adopted prefetch from the previous generation still lands in the image cache.
    await act(async () => {
      prefetchRequests["e-4"]![0]!.resolve({
        blobUrl: "blob:pref-e4",
        width: 800,
        height: 600,
        byteSize: 1024,
      });
      await new Promise((resolve) => window.setTimeout(resolve, 0));
    });

    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("4 / 5")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());

    // The late prefetch was reused: no second full readImage and no duplicate prefetch.
    expect(readImage).toHaveBeenCalledTimes(1);
    expect(prefetchCallsFor("e-4")).toBe(1);
  });
});