// @vitest-environment jsdom
import fs from "node:fs";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  IMAGE_LOAD_TIMEOUT_MS,
  closeCurrentViewerWindow,
  createViewerPlaybackAdapter,
  createWorkspacePlaybackAdapter,
  mapOpenedPlayback,
  mapPlaybackEventKind,
} from "../../src/ipc/playbackAdapter";
import { commands, type CapabilityDescriptorDto } from "../../src/ipc/generated/bindings";

const mockChannels: Array<{ onmessage: (data: unknown) => void }> = [];

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class MockChannel {
    onmessage: (data: unknown) => void;
    constructor(cb: (data: unknown) => void) {
      this.onmessage = cb;
      mockChannels.push(this);
    }
  },
}));

function cap(operationId: string, enabled: boolean): CapabilityDescriptorDto {
  return {
    operationId,
    enabled,
    capabilityFamily: "PK-MEDIA",
    surface: "LOCAL",
    evidenceLevel: "FIXTURE_TESTED",
    status: "CONFIRMED",
    implementedInModule: "M8",
  };
}

describe("playbackAdapter & bindings contract", () => {
  beforeEach(() => {
    mockChannels.length = 0;
    vi.restoreAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("maps OpenedPlaybackDto, control actions incl. select, fitWindow, close, and requestHostAction", async () => {
    const sampleDto = {
      playbackId: "pb-1",
      windowId: "viewer-a",
      generation: 1,
      state: {
        phase: "loading" as const,
        positionMs: 0,
        durationMs: 0,
        variantId: null,
        rate: "r1_0" as const,
        volume: 100,
        muted: false,
        audioTrack: null,
        subtitleTrack: null,
        tracks: [],
      },
      film: {
        items: [
          { entryId: "e-1", entryName: "a.jpg", category: "image" as const, parentId: null, width: 1920, height: 1080, sizeBytes: 1234 },
          { entryId: "e-2", entryName: "b.jpg", category: "image" as const, parentId: null, width: null, height: null, sizeBytes: null },
        ],
        index: 0,
        total: 2,
        truncated: false,
      },
      variants: [],
      resumeFromMs: undefined,
    };

    vi.spyOn(commands, "playbackBootstrap").mockResolvedValue({
      opened: sampleDto,
      expectedSessionId: "sess-1",
      hostActions: ["share", "keepLongEdge"],
      shared: false,
    });
    vi.spyOn(commands, "playbackControl").mockResolvedValue({
      ...sampleDto,
      generation: 2,
      film: { ...sampleDto.film, index: 1 },
    });
    vi.spyOn(commands, "playbackFitWindow").mockResolvedValue({ width: 1200, height: 900 });
    vi.spyOn(commands, "playbackRequestHostAction").mockResolvedValue({ accepted: false, route: "workspace" });
    vi.spyOn(commands, "playbackClose").mockResolvedValue({ closed: true });
    vi.spyOn(commands, "playbackCloseWindow").mockResolvedValue({ closed: true });

    const adapter = createViewerPlaybackAdapter();
    expect(adapter.port.open).toBeUndefined();
    const boot = await adapter.bootstrap();
    expect(boot.expectedSessionId).toBe("sess-1");
    expect(boot.opened.entryId).toBe("e-1");
    expect(boot.capabilities).toEqual({
      share: true,
      star: false,
      details: false,
      download: false,
      move: false,
      copy: false,
      rename: false,
      trash: false,
      openDefaultApp: false,
      unpackTar: false,
      saveShared: false,
      keepLongEdge: true,
    });
    expect(boot.opened.film.items[0]).toMatchObject({ width: 1920, height: 1080 });
    expect(boot.opened.film.items[1]).toMatchObject({ width: null, height: null });
    expect(boot.opened.film.items[0]!.sizeBytes).toBe(1234);
    expect(boot.opened.film.items[1]!.sizeBytes).toBeNull();

    const stepped = await adapter.port.control({
      playbackId: "pb-1",
      windowId: "viewer-a",
      generation: 1,
      action: "select",
      entryId: "e-2",
      expectedSessionId: "sess-1",
    });
    expect(commands.playbackControl).toHaveBeenCalledWith({
      playbackId: "pb-1",
      windowId: "viewer-a",
      generation: 1,
      action: { kind: "select", entryId: "e-2" },
      expectedSessionId: "sess-1",
    });
    expect(stepped.generation).toBe(2);
    expect(stepped.entryId).toBe("e-2");

    const fitted = await adapter.port.fitWindow!({
      key: { playbackId: "pb-1", windowId: "viewer-a", generation: 2 },
      width: 4032,
      height: 3024,
      expectedSessionId: "sess-1",
    });
    expect(fitted).toEqual({ width: 1200, height: 900 });

    const hostRes = await adapter.port.requestHostAction({
      playbackId: "pb-1",
      windowId: "viewer-a",
      generation: 2,
      action: "details",
      expectedSessionId: "sess-1",
    });
    expect(commands.playbackRequestHostAction).toHaveBeenCalledWith({
      playbackId: "pb-1",
      windowId: "viewer-a",
      generation: 2,
      action: "showDetails",
      expectedSessionId: "sess-1",
    });
    expect(hostRes).toEqual({ accepted: false, route: "workspace" });

    const closed = await adapter.port.close({
      playbackId: "pb-1",
      windowId: "viewer-a",
      generation: 2,
      expectedSessionId: "sess-1",
    });
    expect(closed).toEqual({ closed: true });

    await closeCurrentViewerWindow();
    expect(commands.playbackCloseWindow).toHaveBeenCalledTimes(1);
  });

  it("forwards the parts order only when a work page asks for it", async () => {
    const opened = {
      playbackId: "pb-1",
      windowId: "viewer-a",
      generation: 1,
      state: {
        phase: "playing" as const,
        positionMs: 0,
        durationMs: 60_000,
        variantId: "original",
        rate: "r1_0" as const,
        volume: 100,
        muted: false,
        audioTrack: null,
        subtitleTrack: null,
        tracks: [],
      },
      film: {
        items: [{
          entryId: "v1",
          entryName: "[x]abc-476.mp4",
          category: "video" as const,
          parentId: "work",
          width: null,
          height: null,
          sizeBytes: 1000,
        }],
        index: 0,
        total: 1,
        truncated: false,
      },
      variants: [],
      resumeFromMs: undefined,
    };
    const playbackOpen = vi.spyOn(commands, "playbackOpen").mockResolvedValue(opened);
    const playback = createWorkspacePlaybackAdapter({
      operations: [cap("media.stream.resolve", true)],
    }).workspacePlayback!;

    await playback.openMedia({
      entryId: "v1",
      expectedSessionId: "sess-1",
      order: "parts",
    });
    expect(playbackOpen).toHaveBeenLastCalledWith({
      entryId: "v1",
      expectedSessionId: "sess-1",
      order: "parts",
    });

    await playback.openMedia({ entryId: "v1", expectedSessionId: "sess-1" });
    expect(playbackOpen.mock.calls.at(-1)?.[0]).toEqual({
      entryId: "v1",
      expectedSessionId: "sess-1",
    });
    expect(playbackOpen.mock.calls.at(-1)?.[0]).not.toHaveProperty("order");
  });

  it("readImage releases handle URL on image load failure or 15s timeout", async () => {
    vi.useFakeTimers();
    vi.spyOn(commands, "playbackReadImage").mockResolvedValue({ url: "http://mypikpak-media.localhost/h1" });
    const releaseSpy = vi.spyOn(commands, "playbackReleaseMedia").mockResolvedValue({ released: true });

    const realAdapter = createViewerPlaybackAdapter();
    const promise = realAdapter.port.readImage({
      key: { playbackId: "pb-1", windowId: "viewer-a", generation: 1 },
      expectedSessionId: "sess-1",
    });
    const rejection = expect(promise).rejects.toMatchObject({ code: "media_unavailable" });
    await vi.advanceTimersByTimeAsync(IMAGE_LOAD_TIMEOUT_MS + 10);
    await rejection;
    expect(releaseSpy).toHaveBeenCalledWith({
      url: "http://mypikpak-media.localhost/h1",
      expectedSessionId: "sess-1",
    });

    const failAdapter = createViewerPlaybackAdapter({
      loadImage: () => Promise.reject(new Error("decode failed")),
    });
    await expect(
      failAdapter.port.readImage({
        key: { playbackId: "pb-1", windowId: "viewer-a", generation: 1 },
        expectedSessionId: "sess-1",
      }),
    ).rejects.toThrow("decode failed");
    expect(releaseSpy).toHaveBeenCalledTimes(2);
  });

  it("subscribes to playback_event, handles all event kinds, fences old generation, and unsubscribes", async () => {
    vi.spyOn(commands, "playbackEvent").mockResolvedValue(null);
    const adapter = createViewerPlaybackAdapter();
    const received: unknown[] = [];

    const unsub = adapter.port.subscribeEvents(
      { playbackId: "pb-1", windowId: "viewer-a", generation: 2 },
      (evt) => received.push(evt),
    );
    const ch = mockChannels[0]!;

    ch.onmessage({ playbackId: "pb-1", windowId: "viewer-a", generation: 1, kind: "stateChanged", state: { phase: "playing", positionMs: 0, durationMs: 0 } });
    expect(received).toHaveLength(0);

    ch.onmessage({ playbackId: "pb-1", windowId: "viewer-a", generation: 2, kind: { keepLongEdge: { keep: true } } });
    ch.onmessage({ playbackId: "pb-1", windowId: "viewer-a", generation: 3, kind: "stateChanged", state: { phase: "playing", positionMs: 0, durationMs: 0 } });
    ch.onmessage({ playbackId: "pb-1", windowId: "viewer-a", generation: 3, kind: "failed" });
    expect(received).toEqual([
      { playbackId: "pb-1", windowId: "viewer-a", generation: 2, kind: "keepLongEdge", keep: true },
      { playbackId: "pb-1", windowId: "viewer-a", generation: 3, kind: "state", state: "playing" },
      { playbackId: "pb-1", windowId: "viewer-a", generation: 3, kind: "failed", state: "failed" },
    ]);

    unsub();
    ch.onmessage({ playbackId: "pb-1", windowId: "viewer-a", generation: 4, kind: "closed" });
    expect(received).toHaveLength(3);
  });

  it("handles every PlaybackEventKind and command in bindings.ts", () => {
    expect(mapPlaybackEventKind("stateChanged", { phase: "playing" })).toEqual({ kind: "state", state: "playing" });
    expect(mapPlaybackEventKind("positionTick", { phase: "paused" })).toEqual({ kind: "state", state: "paused" });
    expect(mapPlaybackEventKind("buffering")).toEqual({ kind: "state", state: "buffering" });
    expect(mapPlaybackEventKind("failed")).toEqual({ kind: "failed", state: "failed" });
    expect(mapPlaybackEventKind("closed")).toEqual({ kind: "ended", state: "ended" });
    expect(mapPlaybackEventKind("tracksChanged", { phase: "playing" })).toEqual({ kind: "state", state: "playing" });
    expect(mapPlaybackEventKind({ keepLongEdge: { keep: false } })).toEqual({ kind: "keepLongEdge", keep: false });
    expect(
      mapOpenedPlayback({
        playbackId: "p",
        windowId: "w",
        generation: 1,
        state: {
          phase: { failed: "mediaUnavailable" },
          positionMs: 0,
          durationMs: 0,
          variantId: null,
          rate: "r1_0",
          volume: 100,
          muted: false,
          audioTrack: null,
          subtitleTrack: null,
          tracks: [],
        },
        film: { items: [], index: 0, total: 0, truncated: false },
        variants: [],
      }).state,
    ).toBe("failed");

    const bindingsText = fs.readFileSync(
      path.resolve(import.meta.dirname, "../../src/ipc/generated/bindings.ts"),
      "utf8",
    );
    for (const cmd of [
      "playback_open",
      "playback_bootstrap",
      "playback_control",
      "playback_read_image",
      "playback_read_thumbnail",
      "playback_release_media",
      "playback_fit_window",
      "playback_request_host_action",
      "playback_close",
      "playback_close_window",
      "playback_event",
      "workspace_feedback",
      "play_history_list",
      "play_history_issue_clear_token",
      "play_history_clear",
    ]) {
      expect(bindingsText).toContain(`"${cmd}"`);
    }

    const capOff = createWorkspacePlaybackAdapter({ operations: [cap("media.stream.resolve", false)] });
    expect(capOff.canOpenMedia).toBe(false);
    expect(capOff.workspacePlayback).toBeUndefined();

    const adapterText = fs.readFileSync(
      path.resolve(import.meta.dirname, "../../src/ipc/playbackAdapter.ts"),
      "utf8",
    );
    expect(adapterText).not.toContain("@tauri-apps/api/webviewWindow");
    expect(adapterText).not.toContain("@tauri-apps/api/window");
  });

  it("forwards playbackEvent and workspaceFeedback subscription errors to onError", async () => {
    const staleErr = { code: "stale_session", messageKey: "errors.unknown", retry: "none" };
    const sessionErr = { code: "session_changed", messageKey: "errors.unknown", retry: "none" };
    vi.spyOn(commands, "playbackEvent").mockRejectedValue(staleErr);
    vi.spyOn(commands, "workspaceFeedback").mockRejectedValue(sessionErr);

    const viewer = createViewerPlaybackAdapter();
    const viewerErrors: unknown[] = [];
    viewer.port.subscribeEvents(
      { playbackId: "pb-1", windowId: "viewer-a", generation: 1 },
      () => undefined,
      (err) => viewerErrors.push(err),
    );

    const ws = createWorkspacePlaybackAdapter({ operations: [cap("media.stream.resolve", true)] });
    const wsErrors: unknown[] = [];
    ws.workspacePlayback!.subscribeFeedback(
      "sess-1",
      () => undefined,
      (err) => wsErrors.push(err),
    );

    await vi.waitFor(() => {
      expect(viewerErrors).toEqual([staleErr]);
      expect(wsErrors).toEqual([sessionErr]);
    });
  });
});
