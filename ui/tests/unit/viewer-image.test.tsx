// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ViewerPage,
  computeFitScale,
  createInitialImageTransform,
  getEffectiveScale,
  imageTransformReducer,
  type OpenedPlayback,
  type PlaybackEventDto,
  type PlaybackPort,
} from "../../src/features/viewer";

import { fitPlaceholder } from "../../src/features/viewer/state/transform";

afterEach(cleanup);

describe("VWR-B04a placeholder fit", () => {
  it("uses original size and never enlarges it", () => {
    expect(fitPlaceholder(800, 600, { width: 400, height: 200 }, { width: 100, height: 100 })).toEqual({ width: 400, height: 200 });
    expect(fitPlaceholder(800, 600, { width: 1600, height: 1200 }, null)).toEqual({ width: 800, height: 600 });
  });
  it("uses the thumbnail aspect ratio without a scale cap when original size is unknown", () => {
    expect(fitPlaceholder(800, 600, null, { width: 100, height: 50 })).toEqual({ width: 800, height: 400 });
  });
});

function createTestPlaybackPort(overrides: Partial<PlaybackPort> = {}): {
  port: PlaybackPort;
  releasedUrls: string[];
  closeCalls: { playbackId: string; windowId: string; generation: number }[];
  controlCalls: { playbackId: string; windowId: string; generation: number; action: string; entryId?: string }[];
  emitEvent: (evt: PlaybackEventDto) => void;
  listenerCount: () => number;
} {
  const releasedUrls: string[] = [];
  const closeCalls: { playbackId: string; windowId: string; generation: number }[] = [];
  const controlCalls: { playbackId: string; windowId: string; generation: number; action: string; entryId?: string }[] = [];
  const listeners = new Set<(evt: PlaybackEventDto) => void>();
  let currentIndex = 1;
  let generation = 1;

  const items = [
    { entryId: "e-1", name: "图1.jpg", category: "image" as const },
    { entryId: "e-2", name: "图2.jpg", category: "image" as const },
    { entryId: "e-3", name: "图3.jpg", category: "image" as const },
  ];

  const makeOpened = (): OpenedPlayback => ({
    playbackId: "pb-1",
    windowId: "viewer",
    generation,
    entryId: items[currentIndex]!.entryId,
    name: items[currentIndex]!.name,
    state: "ready",
    film: { items, currentIndex },
  });

  const port: PlaybackPort = {
    open: vi.fn(async ({ entryId }) => {
      const idx = items.findIndex((i) => i.entryId === entryId);
      if (idx >= 0) currentIndex = idx;
      return makeOpened();
    }),
    control: vi.fn(async (input) => {
      controlCalls.push({
        playbackId: input.playbackId,
        windowId: input.windowId,
        generation: input.generation,
        action: input.action,
        entryId: input.entryId,
      });
      if (input.action === "step_prev" && currentIndex > 0) {
        currentIndex -= 1;
        generation += 1;
      } else if (input.action === "step_next" && currentIndex < items.length - 1) {
        currentIndex += 1;
        generation += 1;
      } else if (input.action === "select" && input.entryId) {
        const idx = items.findIndex((i) => i.entryId === input.entryId);
        if (idx >= 0) {
          currentIndex = idx;
          generation += 1;
        }
      }
      return makeOpened();
    }),
    close: vi.fn(async (input) => {
      closeCalls.push({
        playbackId: input.playbackId,
        windowId: input.windowId,
        generation: input.generation,
      });
      return { closed: true as const };
    }),
    requestHostAction: vi.fn(async ({ action }) => ({
      accepted: true,
      route: action === "keepLongEdge" ? ("viewer" as const) : ("workspace" as const),
    })),
    subscribeEvents: vi.fn((_key, listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    }),
    readImage: vi.fn(async ({ key }) => ({
      blobUrl: `blob:img-${key.generation}`,
      width: 4032,
      height: 3024,
    })),
    readThumbnail: vi.fn(async ({ entryId }) => ({
      blobUrl: `blob:thumb-${entryId}`,
      byteSize: 2048,
    })),
    release: vi.fn((url: string) => {
      releasedUrls.push(url);
    }),
    ...overrides,
  };

  return {
    port,
    releasedUrls,
    closeCalls,
    controlCalls,
    listenerCount: () => listeners.size,
    emitEvent: (evt) => {
      for (const l of listeners) l(evt);
    },
  };
}

type DeferredImageResult = { blobUrl: string; width: number; height: number; byteSize?: number };

// PERF-R6 harness: five image items, every full-image read and prefetch deferred until the test
// resolves it, so a step can be taken while the target's prefetch is still in flight.
function createPrefetchPort(initialIndex = 2) {
  const items = [
    { entryId: "e-1", name: "图1.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
    { entryId: "e-2", name: "图2.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
    { entryId: "e-3", name: "图3.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
    { entryId: "e-4", name: "图4.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
    { entryId: "e-5", name: "图5.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
  ];
  let currentIndex = initialIndex;
  let generation = 1;
  const fullImageResolvers: ((value: DeferredImageResult) => void)[] = [];
  const deferredPrefetch: Record<string, ((value: DeferredImageResult) => void)[]> = {};
  const deferredPrefetchRejects: Record<string, ((reason?: unknown) => void)[]> = {};
  const releasedUrls: string[] = [];
  const listeners = new Set<(evt: PlaybackEventDto) => void>();

  const makeOpened = (): OpenedPlayback => ({
    playbackId: "pb-1",
    windowId: "viewer",
    generation,
    entryId: items[currentIndex]!.entryId,
    name: items[currentIndex]!.name,
    state: "ready",
    film: { items, currentIndex },
  });

  const readImage = vi.fn<PlaybackPort["readImage"]>(
    () => new Promise((resolve) => { fullImageResolvers.push(resolve); }),
  );
  const prefetchImage = vi.fn<NonNullable<PlaybackPort["prefetchImage"]>>(
    ({ entryId }) =>
      new Promise((resolve, reject) => {
        (deferredPrefetch[entryId] ??= []).push(resolve);
        (deferredPrefetchRejects[entryId] ??= []).push(reject);
      }),
  );

  const port: PlaybackPort = {
    open: vi.fn(async () => makeOpened()),
    control: vi.fn(async (input) => {
      if (input.action === "step_next" && currentIndex < items.length - 1) {
        currentIndex += 1;
        generation += 1;
      } else if (input.action === "step_prev" && currentIndex > 0) {
        currentIndex -= 1;
        generation += 1;
      }
      return makeOpened();
    }),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "workspace" as const })),
    subscribeEvents: vi.fn((_key, listener) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    }),
    readImage,
    prefetchImage,
    readThumbnail: vi.fn(async ({ entryId }) => ({ blobUrl: `blob:thumb-${entryId}`, byteSize: 512 })),
    release: vi.fn((url: string) => { releasedUrls.push(url); }),
  };

  return {
    port,
    items,
    readImage,
    prefetchImage,
    releasedUrls,
    deferredPrefetch,
    prefetchCallsFor: (entryId: string) =>
      prefetchImage.mock.calls.filter((call) => call[0]?.entryId === entryId).length,
    resolveFullImage: (value: DeferredImageResult) => { fullImageResolvers.shift()?.(value); },
    resolvePrefetch: (entryId: string, value: DeferredImageResult) => { deferredPrefetch[entryId]?.shift()?.(value); },
    rejectPrefetch: (entryId: string, reason: unknown) => { deferredPrefetchRejects[entryId]?.shift()?.(reason); },
    emitEvent: (evt: PlaybackEventDto) => {
      for (const listener of [...listeners]) listener(evt);
    },
  };
}

describe("ImageTransform reducer (M8-R14, M8-R29)", () => {  it("computes fit scale for large, small, and rotated images without upscaling small images", () => {
    expect(computeFitScale(1000, 500, 4000, 2000, 0)).toBe(0.25);
    expect(computeFitScale(1000, 500, 400, 300, 0)).toBe(1);
    // Rotated 90° swaps 4000x2000 -> 2000x4000, fit into 1000x500 -> 500/4000 = 0.125
    expect(computeFitScale(1000, 500, 4000, 2000, 90)).toBe(0.125);
  });

  it("zooms from fit scale, supports pointer-anchored wheel, reclamps on rotate/resize, and resets", () => {
    const dims = { viewportWidth: 1000, viewportHeight: 500, imageWidth: 4000, imageHeight: 2000 };
    let state = createInitialImageTransform();
    expect(getEffectiveScale(state, dims)).toBe(0.25);

    // Zoom in from fit (0.25 * 1.25 = 0.313)
    state = imageTransformReducer(state, { type: "zoom_in", ...dims });
    expect(state.fitMode).toBe("custom");
    expect(state.scale).toBe(0.313);

    // Wheel zoom at pointer off-center shifts pan
    state = imageTransformReducer(state, {
      type: "wheel_zoom",
      deltaY: -100,
      pointerX: 800,
      pointerY: 250,
      ...dims,
    });
    expect(state.scale).toBe(0.344);
    expect(state.panX).not.toBe(0);

    // Pan to extreme, then rotate and resize -> reclamps pan within new bounds
    state = imageTransformReducer(state, { type: "pan_by", dx: 5000, dy: 5000, ...dims });
    const rotated = imageTransformReducer(state, { type: "rotate_cw", ...dims });
    expect(rotated.rotation).toBe(90);
    const resized = imageTransformReducer(rotated, {
      type: "reclamp",
      viewportWidth: 400,
      viewportHeight: 300,
      imageWidth: dims.imageWidth,
      imageHeight: dims.imageHeight,
    });
    expect(Math.abs(resized.panX)).toBeLessThanOrEqual(
      (400 + 2000 * resized.scale) / 2 - 80,
    );

    state = imageTransformReducer(state, { type: "reset" });
    expect(state).toEqual(createInitialImageTransform());
  });
});

describe("ViewerPage behavior and session/generation fencing (MU-03..MU-11)", () => {
  it("R17a rate limited read retries with backoff", async () => {
    const calls: number[] = [];
    const readImage = vi.fn<PlaybackPort["readImage"]>(async () => {
      calls.push(Date.now());
      if (calls.length < 3) throw { code: "rate_limited" };
      return { blobUrl: "blob:r17a", width: 800, height: 600 };
    });
    const { port } = createTestPlaybackPort({ readImage });
    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await screen.findByText("800 × 600", {}, { timeout: 3000 });
    expect(calls).toHaveLength(3);
    expect(calls[1]! - calls[0]!).toBeGreaterThanOrEqual(290);
    expect(calls[2]! - calls[1]!).toBeGreaterThanOrEqual(890);
  });

  it("R17a network failed still shows failure card immediately", async () => {
    const readImage = vi.fn<PlaybackPort["readImage"]>().mockRejectedValue({ code: "network_failed" });
    const { port } = createTestPlaybackPort({ readImage });
    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    expect(await screen.findByText("网络连接失败，请检查网络后重试。", {}, { timeout: 250 })).toBeInTheDocument();
    expect(readImage).toHaveBeenCalledTimes(1);
  });
  it("R17 fast step retries rate limited read", async () => {
    const readImage = vi.fn<PlaybackPort["readImage"]>()
      .mockRejectedValueOnce({ code: "rate_limited" })
      .mockResolvedValue({ blobUrl: "blob:r17-retry", width: 800, height: 600 });
    const { port } = createTestPlaybackPort({ readImage });
    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await screen.findByText("800 × 600");
    expect(readImage).toHaveBeenCalledTimes(2);
  });

  it("R17 error copy distinguishes rate limit", async () => {
    const { port } = createTestPlaybackPort({ readImage: vi.fn().mockRejectedValue({ code: "rate_limited" }) });
    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    expect(await screen.findByText("请求过于频繁，请稍后重试。", {}, { timeout: 3000 })).toBeInTheDocument();
  });
  it("serializes step requests, ignores second key press while in-flight, and closes active key once on unmount", async () => {
    let resolveStep!: (val: OpenedPlayback) => void;
    const { port, controlCalls, closeCalls } = createTestPlaybackPort({
      control: vi.fn(async (input) => {
        controlCalls.push({
          playbackId: input.playbackId,
          windowId: input.windowId,
          generation: input.generation,
          action: input.action,
        });
        return new Promise<OpenedPlayback>((resolve) => {
          resolveStep = resolve;
        });
      }),
    });

    const { unmount } = render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("4032 × 3024")).toBeInTheDocument());

    // Press Next twice quickly while deferred.
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    expect(controlCalls).toHaveLength(1);

    resolveStep({
      playbackId: "pb-1",
      windowId: "viewer",
      generation: 2,
      entryId: "e-3",
      name: "图3.jpg",
      state: "ready",
      film: {
        items: [
          { entryId: "e-1", name: "图1.jpg", category: "image" },
          { entryId: "e-2", name: "图2.jpg", category: "image" },
          { entryId: "e-3", name: "图3.jpg", category: "image" },
        ],
        currentIndex: 2,
      },
    });

    await waitFor(() => expect(screen.getByText("3 / 3")).toBeInTheDocument());

    unmount();
    expect(closeCalls).toEqual([{ playbackId: "pb-1", windowId: "viewer", generation: 2 }]);
  });

  it("closes late open() after unmount and does not trigger onSessionChanged on stale_session", async () => {
    let resolveOpen!: (val: OpenedPlayback) => void;
    const { port, closeCalls } = createTestPlaybackPort({
      open: vi.fn(
        () =>
          new Promise<OpenedPlayback>((resolve) => {
            resolveOpen = resolve;
          }),
      ),
    });

    const { unmount } = render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    unmount();

    resolveOpen({
      playbackId: "pb-late",
      windowId: "viewer",
      generation: 1,
      entryId: "e-2",
      state: "ready",
      film: { items: [{ entryId: "e-2", name: "图2.jpg", category: "image" }], currentIndex: 0 },
    });

    await waitFor(() => {
      expect(closeCalls).toEqual([{ playbackId: "pb-late", windowId: "viewer", generation: 1 }]);
    });

    // stale_session on control must not invoke onSessionChanged (logout path).
    const onSessionChanged = vi.fn();
    const staleSetup = createTestPlaybackPort({
      control: vi.fn(async () => {
        throw { code: "stale_session" };
      }),
    });
    render(
      <ViewerPage
        port={staleSetup.port}
        entryId="e-2"
        sessionId="s-1"
        onSessionChanged={onSessionChanged}
      />,
    );
    await waitFor(() => expect(screen.getByText("2 / 3")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("会话已刷新，请重试操作")).toBeInTheDocument());
    expect(onSessionChanged).not.toHaveBeenCalled();
  });

  it("preserves current image on failed step (MU-08) and adopts higher generation + keepLongEdge events (MU-09)", async () => {
    const { port, emitEvent, controlCalls } = createTestPlaybackPort();
    let stepFail = true;
    port.control = vi.fn<PlaybackPort["control"]>(async (input) => {
      controlCalls.push({
        playbackId: input.playbackId,
        windowId: input.windowId,
        generation: input.generation,
        action: input.action,
      });
      if (stepFail) {
        stepFail = false;
        throw { code: "network_failed" };
      }
      return {
        playbackId: "pb-1",
        windowId: "viewer",
        generation: input.generation + 1,
        entryId: "e-3",
        name: "图3.jpg",
        state: "ready",
        film: {
          items: [
            { entryId: "e-1", name: "图1.jpg", category: "image" },
            { entryId: "e-2", name: "图2.jpg", category: "image" },
            { entryId: "e-3", name: "图3.jpg", category: "image" },
          ],
          currentIndex: 2,
        },
      };
    });

    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("4032 × 3024")).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("切换失败，已保留当前图片")).toBeInTheDocument());
    expect(screen.queryByText("预览读取失败")).not.toBeInTheDocument();
    expect(screen.getByText("2 / 3")).toBeInTheDocument();

    // Higher generation event is adopted; keepLongEdge updates from event (M8-R26).
    emitEvent({ playbackId: "pb-1", windowId: "viewer", generation: 5, kind: "keepLongEdge", keep: true });
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("3 / 3")).toBeInTheDocument());
    expect(controlCalls[1]!.generation).toBe(5);
  });

  it("ignores arrow keys when more menu is open and Escape closes menu first (MU-11)", async () => {
    const { port } = createTestPlaybackPort();
    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("2 / 3")).toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
    expect(screen.getByRole("menu")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(port.control).not.toHaveBeenCalled();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(port.close).not.toHaveBeenCalled();
  });

  it("MU-22: releases stepInFlightRef after control so second Next works while first readImage is pending, and releases late image", async () => {
    let resolveImg2!: (v: { blobUrl: string; width: number; height: number }) => void;
    const { port, releasedUrls } = createTestPlaybackPort({
      readImage: vi.fn<PlaybackPort["readImage"]>(({ key }) => {
        if (key.generation === 2) {
          return new Promise((resolve) => { resolveImg2 = resolve; });
        }
        return Promise.resolve({ blobUrl: `blob:img-${key.generation}`, width: 1000, height: 800 });
      }),
    });

    render(<ViewerPage port={port} entryId="e-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("1000 × 800")).toBeInTheDocument());

    // Step 1 -> 2 (image 2 deferred)
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("2 / 3")).toBeInTheDocument());

    // Step 2 -> 3 immediately while image 2 is still pending!
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("3 / 3")).toBeInTheDocument());

    // Late image 2 resolves -> must be released and not shown.
    resolveImg2({ blobUrl: "blob:late-img-2", width: 200, height: 200 });
    await waitFor(() => expect(releasedUrls).toContain("blob:late-img-2"));
    expect(screen.getByText("1000 × 800")).toBeInTheDocument();
  });

  it("MU-23 & MU-25: shows — and disables zoom/fit/rotate on failed state, then refetches once on reconnect event", async () => {
    let failFirst = true;
    const { port, emitEvent, listenerCount } = createTestPlaybackPort({
      readImage: vi.fn<PlaybackPort["readImage"]>(async ({ key }) => {
        if (failFirst) {
          failFirst = false;
          throw { code: "network_failed" };
        }
        return { blobUrl: `blob:rec-${key.generation}`, width: 1200, height: 900 };
      }),
    });

    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("预览读取失败")).toBeInTheDocument());
    expect(screen.getByRole("button", { name: "—" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "适应窗口" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "向右旋转" })).toBeDisabled();
    await waitFor(() => expect(listenerCount()).toBeGreaterThan(0));

    // Reconnect event with higher generation and state="playing" refetches once.
    emitEvent({ playbackId: "pb-1", windowId: "viewer", generation: 2, kind: "state", state: "playing" });
    await waitFor(() => expect(screen.getByText("1200 × 900")).toBeInTheDocument());
    expect(screen.getByRole("button", { name: "适应窗口" })).toBeEnabled();
    expect(port.readImage).toHaveBeenCalledTimes(2);
  });

  it("PERF-F08 / I1-a: shows large thumbnail in fitted box while full image loads, and keeps it until the original covers it (VWR-B04b)", async () => {
    let resolveFull!: (v: { blobUrl: string; width: number; height: number }) => void;
    const readThumbnail = vi.fn<PlaybackPort["readThumbnail"]>(async ({ entryId }) => ({
      blobUrl: `blob:preview-${entryId}`,
      byteSize: 2048,
    }));
    const { port, releasedUrls } = createTestPlaybackPort({
      readImage: vi.fn<PlaybackPort["readImage"]>(
        () => new Promise((resolve) => { resolveFull = resolve; }),
      ),
      readThumbnail,
    });

    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await waitFor(() => {
      const preview = document.querySelector("img.mp-viewer-image--preview") as HTMLImageElement | null;
      expect(preview).not.toBeNull();
      expect(preview?.getAttribute("src")).toBe("blob:preview-e-2");
    });
    expect(readThumbnail).toHaveBeenCalledWith(
      expect.objectContaining({ entryId: "e-2", large: true }),
    );

    resolveFull({ blobUrl: "blob:full-e-2", width: 2000, height: 1500 });
    await waitFor(() => expect(screen.getByText("2000 × 1500")).toBeInTheDocument());
    // Not loaded in the page yet: the original waits and the small picture is untouched.
    const original = document.querySelector<HTMLImageElement>("img.mp-viewer-image--waiting")!;
    expect(original.getAttribute("src")).toBe("blob:full-e-2");
    expect(document.querySelector("img.mp-viewer-image--entering")).toBeNull();
    expect(document.querySelector("img.mp-viewer-image--preview")).not.toBeNull();

    // Loaded: it enters over the small picture, which stays until the entrance has ended.
    fireEvent.load(original);
    expect(document.querySelector("img.mp-viewer-image--entering")).toBe(original);
    expect(document.querySelector("img.mp-viewer-image--preview")).not.toBeNull();
    expect(releasedUrls).not.toContain("blob:preview-e-2");

    // jsdom has no AnimationEvent, and React then listens for the prefixed name.
    const ended = new Event("AnimationEvent" in window ? "animationend" : "webkitAnimationEnd", { bubbles: true });
    Object.defineProperty(ended, "animationName", { value: "mp-viewer-image-fade-in" });
    fireEvent(original, ended);
    expect(document.querySelector("img.mp-viewer-image--preview")).toBeNull();
    expect(releasedUrls).toContain("blob:preview-e-2");
  });

  it("I1-a: skips cross-fade under prefers-reduced-motion: reduce", async () => {
    const origMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)",
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));
    try {
      let resolveFull!: (v: { blobUrl: string; width: number; height: number }) => void;
      const { port, releasedUrls } = createTestPlaybackPort({
        readImage: vi.fn<PlaybackPort["readImage"]>(
          () => new Promise((resolve) => { resolveFull = resolve; }),
        ),
        readThumbnail: vi.fn<PlaybackPort["readThumbnail"]>(async ({ entryId }) => ({
          blobUrl: `blob:preview-${entryId}`,
          byteSize: 2048,
        })),
      });

      render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
      await waitFor(() => expect(document.querySelector("img.mp-viewer-image--preview")).not.toBeNull());

      resolveFull({ blobUrl: "blob:full-e-2", width: 2000, height: 1500 });
      await waitFor(() => expect(screen.getByText("2000 × 1500")).toBeInTheDocument());
      expect(document.querySelector("img.mp-viewer-image--preview")).not.toBeNull();
      fireEvent.load(document.querySelector("img.mp-viewer-image--waiting")!);
      expect(document.querySelector("img.mp-viewer-image--preview")).toBeNull();
      expect(document.querySelector("img.mp-viewer-image--entering")).toBeNull();
      expect(releasedUrls).toContain("blob:preview-e-2");
    } finally {
      window.matchMedia = origMatchMedia;
    }
  });

  it("I1-c: prefetches ±2 neighbours before ready (max 2 in flight), cancels on navigation, and hits LRU when going back", async () => {
    const fiveItems = [
      { entryId: "e-1", name: "图1.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
      { entryId: "e-2", name: "图2.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
      { entryId: "e-3", name: "图3.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
      { entryId: "e-4", name: "图4.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
      { entryId: "e-5", name: "图5.jpg", category: "image" as const, modifiedAt: "2026-11-01T00:00:00Z", sizeBytes: 1024 },
    ];
    let currentIndex = 2;
    let generation = 1;
    let resolveCurrent!: (v: { blobUrl: string; width: number; height: number; byteSize?: number }) => void;
    const readImage = vi.fn<PlaybackPort["readImage"]>(
      () => new Promise((resolve) => { resolveCurrent = resolve; }),
    );
    const deferredPrefetch: Record<string, ((v: { blobUrl: string; width: number; height: number; byteSize?: number }) => void)[]> = {};
    const releasedUrls: string[] = [];
    const port: PlaybackPort = {
      open: vi.fn(async () => ({
        playbackId: "pb-1",
        windowId: "viewer",
        generation,
        entryId: fiveItems[currentIndex]!.entryId,
        name: fiveItems[currentIndex]!.name,
        state: "ready" as const,
        film: { items: fiveItems, currentIndex },
      })),
      control: vi.fn(async (input) => {
        if (input.action === "step_next" && currentIndex < fiveItems.length - 1) {
          currentIndex += 1;
          generation += 1;
        } else if (input.action === "step_prev" && currentIndex > 0) {
          currentIndex -= 1;
          generation += 1;
        }
        return {
          playbackId: "pb-1",
          windowId: "viewer",
          generation,
          entryId: fiveItems[currentIndex]!.entryId,
          name: fiveItems[currentIndex]!.name,
          state: "ready" as const,
          film: { items: fiveItems, currentIndex },
        };
      }),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(async () => ({ accepted: true, route: "workspace" as const })),
      subscribeEvents: vi.fn(() => () => {}),
      readImage,
      prefetchImage: vi.fn<NonNullable<PlaybackPort["prefetchImage"]>>(
        ({ entryId }) =>
          new Promise((resolve) => {
            (deferredPrefetch[entryId] ??= []).push(resolve);
          }),
      ),
      readThumbnail: vi.fn(async ({ entryId }) => ({ blobUrl: `blob:thumb-${entryId}`, byteSize: 512 })),
      release: vi.fn((url) => releasedUrls.push(url)),
    };

    render(<ViewerPage port={port} entryId="e-3" sessionId="s-1" />);
    // Prefetch starts before readImage resolves, capped at 3 in flight (+1: e-4, -1: e-2, +2: e-5).
    await waitFor(() => {
      expect(Object.keys(deferredPrefetch).sort()).toEqual(["e-2", "e-4", "e-5"]);
    });

    // Resolve one in-flight prefetch -> next neighbour in ±3 (e-1) starts immediately.
    deferredPrefetch["e-4"]?.[0]?.({ blobUrl: "blob:pref-e4", width: 800, height: 600, byteSize: 1024 });
    await waitFor(() => {
      expect(Object.keys(deferredPrefetch).sort()).toEqual(["e-1", "e-2", "e-4", "e-5"]);
    });

    // Finish current e-3 image.
    resolveCurrent({ blobUrl: "blob:full-e3", width: 1000, height: 800, byteSize: 1024 });
    await waitFor(() => expect(screen.getByText("1000 × 800")).toBeInTheDocument());
    expect(readImage).toHaveBeenCalledTimes(1);

    // Step to e-4 (already prefetched -> instant LRU hit, no new readImage call; e-2 still in flight gets cancelled).
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    expect(readImage).toHaveBeenCalledTimes(1);

    // Stale e-2 prefetch from previous position (index 0) arrives -> released, not cached.
    deferredPrefetch["e-2"]?.[0]?.({ blobUrl: "blob:stale-e2", width: 100, height: 100, byteSize: 1024 });
    await waitFor(() => expect(releasedUrls).toContain("blob:stale-e2"));

    // Step back to e-3 -> instant LRU hit, still only 1 readImage call!
    fireEvent.click(screen.getByRole("button", { name: "上一张" }));
    await waitFor(() => expect(screen.getByText("1000 × 800")).toBeInTheDocument());
    expect(readImage).toHaveBeenCalledTimes(1);
  });

  it("MU-24 step adopts in-flight prefetch of the target", async () => {
    const h = createPrefetchPort(2);
    render(<ViewerPage port={h.port} entryId="e-3" sessionId="s-1" />);
    await waitFor(() => expect(Object.keys(h.deferredPrefetch).sort()).toEqual(["e-2", "e-4", "e-5"]));

    h.resolveFullImage({ blobUrl: "blob:full-e3", width: 1000, height: 800, byteSize: 1024 });
    await waitFor(() => expect(screen.getByText("1000 × 800")).toBeInTheDocument());
    expect(h.readImage).toHaveBeenCalledTimes(1);

    // Step to e-4 while its prefetch download is still in flight.
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("4 / 5")).toBeInTheDocument());
    // The in-flight download was adopted instead of re-downloading from scratch.
    expect(h.readImage).toHaveBeenCalledTimes(1);

    h.resolvePrefetch("e-4", { blobUrl: "blob:pref-e4", width: 800, height: 600, byteSize: 1024 });
    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());

    expect(h.readImage).toHaveBeenCalledTimes(1);
    expect(h.prefetchCallsFor("e-4")).toBe(1);
    expect(h.releasedUrls).not.toContain("blob:pref-e4");
  });

  it("fast_step_falls_back_to_read_image_when_adopted_prefetch_rejects_stale_session (VWR-FS-01)", async () => {
    const h = createPrefetchPort(2);
    render(<ViewerPage port={h.port} entryId="e-3" sessionId="s-1" />);
    await waitFor(() => expect(Object.keys(h.deferredPrefetch).sort()).toEqual(["e-2", "e-4", "e-5"]));

    h.resolveFullImage({ blobUrl: "blob:full-e3", width: 1000, height: 800, byteSize: 1024 });
    await waitFor(() => expect(screen.getByText("1000 × 800")).toBeInTheDocument());
    expect(h.readImage).toHaveBeenCalledTimes(1);

    // Step to e-4 while its gen-1 prefetch is still in flight: the download is adopted.
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("4 / 5")).toBeInTheDocument());
    expect(h.readImage).toHaveBeenCalledTimes(1);

    // The adopted prefetch was issued under gen 1 and rejects stale_session after the step.
    h.rejectPrefetch("e-4", { code: "stale_session" });
    await waitFor(() => expect(h.readImage).toHaveBeenCalledTimes(2));
    expect(h.readImage.mock.calls[1]![0].key.generation).toBe(2);
    expect(screen.queryByText("预览读取失败")).not.toBeInTheDocument();

    h.resolveFullImage({ blobUrl: "blob:fallback-e4", width: 800, height: 600, byteSize: 1024 });
    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    expect(screen.queryByText("预览读取失败")).not.toBeInTheDocument();
  });

  it("rapid_step_clicks_coalesce_instead_of_dropping (VWR-FS-03)", async () => {
    const items = [
      { entryId: "e-1", name: "图1.jpg", category: "image" as const },
      { entryId: "e-2", name: "图2.jpg", category: "image" as const },
      { entryId: "e-3", name: "图3.jpg", category: "image" as const },
    ];
    let currentIndex = 0;
    let generation = 1;
    let firstControl = true;
    let resolveFirst!: (value: OpenedPlayback) => void;
    const makeOpened = (): OpenedPlayback => ({
      playbackId: "pb-1",
      windowId: "viewer",
      generation,
      entryId: items[currentIndex]!.entryId,
      name: items[currentIndex]!.name,
      state: "ready",
      film: { items, currentIndex },
    });
    const { port, controlCalls } = createTestPlaybackPort({
      open: vi.fn(async () => makeOpened()),
      control: vi.fn(async (input) => {
        controlCalls.push({
          playbackId: input.playbackId,
          windowId: input.windowId,
          generation: input.generation,
          action: input.action,
          entryId: input.entryId,
        });
        if (input.action === "step_next" && currentIndex < items.length - 1) {
          currentIndex += 1;
          generation += 1;
        } else if (input.action === "select" && input.entryId) {
          const idx = items.findIndex((item) => item.entryId === input.entryId);
          if (idx >= 0) {
            currentIndex = idx;
            generation += 1;
          }
        }
        if (firstControl) {
          firstControl = false;
          return new Promise<OpenedPlayback>((resolve) => { resolveFirst = resolve; });
        }
        return makeOpened();
      }),
    });

    render(<ViewerPage port={port} entryId="e-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("1 / 3")).toBeInTheDocument());

    // Three rapid Next clicks while the first control is pending: two queue up (clamped to last).
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    expect(controlCalls).toHaveLength(1);

    resolveFirst(makeOpened());
    await waitFor(() => expect(screen.getByText("3 / 3")).toBeInTheDocument());
    expect(controlCalls).toHaveLength(2);
    expect(controlCalls[1]).toMatchObject({ action: "select", entryId: "e-3", generation: 2 });
    await waitFor(() => expect(port.readImage).toHaveBeenCalledWith(
      expect.objectContaining({ key: expect.objectContaining({ generation: 3 }) }),
    ));
  });

  it("MU-26 prefetch effect stable across film identity refresh", async () => {
    const h = createPrefetchPort(2);
    render(<ViewerPage port={h.port} entryId="e-3" sessionId="s-1" />);
    await waitFor(() => expect(Object.keys(h.deferredPrefetch).sort()).toEqual(["e-2", "e-4", "e-5"]));

    // Projection refresh: brand-new items array identity, same keys and same currentIndex.
    h.emitEvent({
      playbackId: "pb-1",
      windowId: "viewer",
      generation: 1,
      kind: "filmChanged",
      film: { items: h.items.map((item) => ({ ...item })), currentIndex: 2 },
    });
    await waitFor(() => new Promise((resolve) => window.setTimeout(resolve, 0)));

    // No cancel-and-restart: the same two downloads are still the only ones in flight.
    expect(h.prefetchCallsFor("e-4")).toBe(1);
    expect(h.prefetchCallsFor("e-2")).toBe(1);

    h.resolvePrefetch("e-4", { blobUrl: "blob:pref-e4", width: 800, height: 600, byteSize: 1024 });
    await waitFor(() => expect(h.prefetchCallsFor("e-5")).toBeLessThanOrEqual(1));
    expect(h.releasedUrls).not.toContain("blob:pref-e4");

    // The surviving download is served on the next step without re-reading the image.
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.getByText("800 × 600")).toBeInTheDocument());
    expect(h.readImage).toHaveBeenCalledTimes(1);
    expect(h.prefetchCallsFor("e-4")).toBe(1);
  });

  it("PERF-R7 prefetch window 3 concurrency 3", async () => {
    const nineItems = Array.from({ length: 9 }, (_, i) => ({
      entryId: `e-${i + 1}`,
      name: `图${i + 1}.jpg`,
      category: "image" as const,
      modifiedAt: "2026-11-01T00:00:00Z",
      sizeBytes: 1024,
    }));
    const deferredPrefetch: Record<string, ((v: DeferredImageResult) => void)[]> = {};
    const prefetchImage = vi.fn<NonNullable<PlaybackPort["prefetchImage"]>>(
      ({ entryId }) =>
        new Promise((resolve) => {
          (deferredPrefetch[entryId] ??= []).push(resolve);
        }),
    );
    const port: PlaybackPort = {
      open: vi.fn(async () => ({
        playbackId: "pb-1",
        windowId: "viewer",
        generation: 1,
        entryId: "e-5",
        name: "图5.jpg",
        state: "ready" as const,
        film: { items: nineItems, currentIndex: 4 },
      })),
      control: vi.fn(async () => ({
        playbackId: "pb-1",
        windowId: "viewer",
        generation: 1,
        entryId: "e-5",
        name: "图5.jpg",
        state: "ready" as const,
        film: { items: nineItems, currentIndex: 4 },
      })),
      close: vi.fn(async () => ({ closed: true as const })),
      requestHostAction: vi.fn(async () => ({ accepted: true, route: "workspace" as const })),
      subscribeEvents: vi.fn(() => () => {}),
      readImage: vi.fn(async () => ({ blobUrl: "blob:full-e5", width: 1000, height: 800, byteSize: 1024 })),
      prefetchImage,
      readThumbnail: vi.fn(async ({ entryId }) => ({ blobUrl: `blob:thumb-${entryId}`, byteSize: 512 })),
      release: vi.fn(),
    };

    render(<ViewerPage port={port} entryId="e-5" sessionId="s-1" />);
    // Concurrency 3: +1 (e-6), -1 (e-4), +2 (e-7) start immediately.
    await waitFor(() => {
      expect(Object.keys(deferredPrefetch).sort()).toEqual(["e-4", "e-6", "e-7"]);
    });

    // Resolve one -> -2 (e-3) starts.
    deferredPrefetch["e-6"]?.[0]?.({ blobUrl: "blob:pref-e6", width: 800, height: 600, byteSize: 1024 });
    await waitFor(() => {
      expect(Object.keys(deferredPrefetch).sort()).toEqual(["e-3", "e-4", "e-6", "e-7"]);
    });

    // Resolve remaining -> +3 (e-8) and -3 (e-2) start; ±4 (e-1, e-9) never start.
    deferredPrefetch["e-4"]?.[0]?.({ blobUrl: "blob:pref-e4", width: 800, height: 600, byteSize: 1024 });
    deferredPrefetch["e-7"]?.[0]?.({ blobUrl: "blob:pref-e7", width: 800, height: 600, byteSize: 1024 });
    await waitFor(() => {
      expect(Object.keys(deferredPrefetch).sort()).toEqual(["e-2", "e-3", "e-4", "e-6", "e-7", "e-8"]);
    });
    expect(deferredPrefetch["e-1"]).toBeUndefined();
    expect(deferredPrefetch["e-9"]).toBeUndefined();
  });

  it("computes fit scale for 1524x2048 without 16% under-scaling and omits filmstrip edge group buttons (U4)", async () => {
    expect(computeFitScale(1280, 640, 1524, 2048, 0)).toBeCloseTo(640 / 2048, 5);
    expect(computeFitScale(1280, 640, 400, 300, 0)).toBe(1);

    const { port } = createTestPlaybackPort({
      readImage: vi.fn(async ({ key }) => ({
        blobUrl: `blob:img-${key.generation}`,
        width: 1524,
        height: 2048,
      })),
    });
    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("1524 × 2048")).toBeInTheDocument());
    expect(screen.getByRole("button", { name: "31%" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "上一组" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "下一组" })).not.toBeInTheDocument();
  });

  it("UI-R58-B1: edge previous/next show for interior items, step on click, and hide at first/last", async () => {
    const { port } = createTestPlaybackPort();
    render(<ViewerPage port={port} entryId="e-2" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("4032 × 3024")).toBeInTheDocument());

    // Interior item: both edge buttons present; toolbar no longer renders 上一项/下一项 (UI-R58-E2).
    const prev = screen.getByRole("button", { name: "上一张" });
    const next = screen.getByRole("button", { name: "下一张" });
    expect(prev).toBeInTheDocument();
    expect(next).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "上一项" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "下一项" })).not.toBeInTheDocument();

    fireEvent.click(next);
    await waitFor(() => expect(screen.getByText("3 / 3")).toBeInTheDocument());

    // At the last item the 下一张 edge button is hidden; 上一张 stays.
    expect(screen.queryByRole("button", { name: "下一张" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "上一张" })).toBeInTheDocument();
  });

  it("UI-69 with a single image the end of the film offers no other item", async () => {
    const { port } = createTestPlaybackPort();
    const opened = await port.open!({ entryId: "e-1", expectedSessionId: "s-1" });
    port.open = vi.fn(async () => ({ ...opened, film: { items: opened.film.items.slice(0, 1), currentIndex: 0 } }));
    render(<ViewerPage port={port} entryId="e-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("1 / 1")).toBeInTheDocument());
    expect(document.querySelector(".mp-viewer-side-nav")).toBeNull();
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(await screen.findByText("已是最后一项")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "回到当前媒体" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "上一项" })).not.toBeInTheDocument();
  });

  it("UI-R58-B1: at the first item the 上一张 edge button is hidden and ←/→ keys still step", async () => {
    const { port } = createTestPlaybackPort();
    render(<ViewerPage port={port} entryId="e-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("4032 × 3024")).toBeInTheDocument());

    expect(screen.queryByRole("button", { name: "上一张" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "下一张" })).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => expect(screen.getByText("2 / 3")).toBeInTheDocument());
    expect(screen.getByRole("button", { name: "上一张" })).toBeInTheDocument();
  });
});
