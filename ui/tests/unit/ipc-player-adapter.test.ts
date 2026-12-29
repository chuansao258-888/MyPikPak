// @vitest-environment jsdom
import fs from "node:fs";
import path from "node:path";
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { usePlayerSession } from "../../src/features/player/hooks/usePlayerSession";
import type { PlayerEvent } from "../../src/features/player";
import { commands, type OpenedPlaybackDto_Serialize } from "../../src/ipc/generated/bindings";
import {
  createViewerPlaybackAdapter,
  mapOpenedPlayback,
  mapPlaybackEventKind,
} from "../../src/ipc/playbackAdapter";
import { mapPlayerEvent, mapPlayerState } from "../../src/ipc/playerAdapter";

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

function makeOpenedDto(overrides: Partial<OpenedPlaybackDto_Serialize> = {}): OpenedPlaybackDto_Serialize {
  return {
    playbackId: "pb-1",
    windowId: "viewer-a",
    generation: 1,
    state: {
      phase: "playing",
      positionMs: 1200,
      durationMs: 60_000,
      variantId: "v-orig",
      rate: "r1_0",
      volume: 80,
      muted: false,
      audioTrack: "a-1",
      subtitleTrack: "s-1",
      tracks: [
        { trackId: "a-1", kind: "audio", label: "Japanese", language: "ja", embedded: true },
        { trackId: "s-1", kind: "subtitle", label: "Chinese", language: "zh", embedded: false },
      ],
    },
    film: {
      items: [
        { entryId: "v-1", entryName: "movie.mp4", category: "video", parentId: null, width: null, height: null, sizeBytes: null },
        { entryId: "v-2", entryName: "next.mp4", category: "video", parentId: null, width: null, height: null, sizeBytes: null },
      ],
      index: 0,
      total: 2,
      truncated: false,
    },
    variants: [
      { variantId: "v-orig", label: "原画", selectable: true },
      { variantId: "v-720", label: "720p", selectable: true },
      { variantId: "v-480", label: "480p", selectable: false },
    ],
    resumeFromMs: 1200,
    ...overrides,
  };
}

const makeBootstrap = (dto = makeOpenedDto()) => ({
  opened: dto,
  expectedSessionId: "sess-1",
  hostActions: ["showDetails" as const],
  shared: false,
});

const K1 = { playbackId: "pb-1", windowId: "viewer-a", generation: 1 };

describe("playerAdapter & viewer player integration", () => {
  beforeEach(() => {
    mockChannels.length = 0;
    vi.restoreAllMocks();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("shared_channel_for_both_subscriptions", () => {
    const spy = vi.spyOn(commands, "playbackEvent").mockResolvedValue(null);
    const { port, playerPort } = createViewerPlaybackAdapter();
    const viewerEvts: unknown[] = [];
    const playerEvts: PlayerEvent[] = [];

    const u1 = port.subscribeEvents(K1, (e) => viewerEvts.push(e));
    const u2 = playerPort.subscribePlayerEvents!(K1, (e) => playerEvts.push(e));

    expect(spy).toHaveBeenCalledTimes(1);
    expect(mockChannels).toHaveLength(1);
    mockChannels[0]!.onmessage({ ...K1, kind: "positionTick", positionMs: 5000 });
    expect(viewerEvts).toHaveLength(1);
    expect(playerEvts).toEqual([{ ...K1, kind: "tick", positionMs: 5000 }]);
    u1();
    u2();
  });

  it("last_unsubscribe_cancels_the_channel", () => {
    vi.spyOn(commands, "playbackEvent").mockResolvedValue(null);
    const { port, playerPort } = createViewerPlaybackAdapter();
    const viewerEvts: unknown[] = [];
    const playerEvts: PlayerEvent[] = [];

    const u1 = port.subscribeEvents(K1, (e) => viewerEvts.push(e));
    const u2 = playerPort.subscribePlayerEvents!(K1, (e) => playerEvts.push(e));

    u1();
    mockChannels[0]!.onmessage({ ...K1, kind: "positionTick", positionMs: 2000 });
    expect(viewerEvts).toHaveLength(0);
    expect(playerEvts).toHaveLength(1);

    u2();
    mockChannels[0]!.onmessage({ ...K1, kind: "positionTick", positionMs: 3000 });
    expect(playerEvts).toHaveLength(1);
  });

  it("new_generation_opens_one_new_channel", () => {
    const spy = vi.spyOn(commands, "playbackEvent").mockResolvedValue(null);
    const { port, playerPort } = createViewerPlaybackAdapter();
    const k2 = { ...K1, generation: 2 };
    const gen2Evts: PlayerEvent[] = [];

    const u1 = port.subscribeEvents(K1, () => undefined);
    const u2 = playerPort.subscribePlayerEvents!(K1, () => undefined);
    u1();
    u2();

    const u3 = port.subscribeEvents(k2, () => undefined);
    const u4 = playerPort.subscribePlayerEvents!(k2, (e) => gen2Evts.push(e));

    expect(spy).toHaveBeenCalledTimes(2);
    expect(mockChannels).toHaveLength(2);
    mockChannels[1]!.onmessage({ ...k2, kind: "positionTick", positionMs: 900 });
    expect(gen2Evts).toHaveLength(1);
    u3();
    u4();
  });

  it("late_events_of_old_key_are_dropped", () => {
    vi.spyOn(commands, "playbackEvent").mockResolvedValue(null);
    const { playerPort } = createViewerPlaybackAdapter();
    const k3 = { ...K1, generation: 3 };
    const received: PlayerEvent[] = [];

    const unsub = playerPort.subscribePlayerEvents!(k3, (e) => received.push(e));
    mockChannels[0]!.onmessage({ ...K1, generation: 2, kind: "positionTick", positionMs: 100 });
    mockChannels[0]!.onmessage({ playbackId: "pb-1", windowId: "viewer-b", generation: 3, kind: "positionTick", positionMs: 200 });
    expect(received).toHaveLength(0);

    unsub();
    mockChannels[0]!.onmessage({ ...k3, kind: "positionTick", positionMs: 300 });
    expect(received).toHaveLength(0);
  });

  it("subscription_error_reaches_both_listeners_once", async () => {
    vi.spyOn(commands, "playbackEvent").mockRejectedValue({ code: "stale_session", messageKey: "ipc.stale_session", retry: "none" });
    const { port, playerPort } = createViewerPlaybackAdapter();
    const viewerErrors: unknown[] = [];
    const playerErrors: unknown[] = [];

    port.subscribeEvents(K1, () => undefined, (err) => viewerErrors.push(err));
    playerPort.subscribePlayerEvents!(K1, () => undefined, (err) => playerErrors.push(err));

    await waitFor(() => {
      expect(viewerErrors).toHaveLength(1);
      expect(playerErrors).toHaveLength(1);
    });
    expect(viewerErrors[0]).toMatchObject({ code: "stale_session" });
    expect(playerErrors[0]).toMatchObject({ code: "stale_session" });
  });

  it("initial_state_is_exact_per_key", async () => {
    const { bootstrap, playerPort } = createViewerPlaybackAdapter();
    vi.spyOn(commands, "playbackBootstrap").mockResolvedValue(makeBootstrap(makeOpenedDto({ generation: 1 })));
    await bootstrap();

    expect(playerPort.getInitialState!(K1)).toMatchObject({
      phase: "playing",
      positionMs: 1200,
      rate: "R1_0",
      volume: 80,
      muted: false,
      audioTrackId: "a-1",
      subtitleTrackId: "s-1",
      resumeFromMs: 1200,
    });
    expect(playerPort.getInitialState!({ ...K1, generation: 2 })).toBeUndefined();
    expect(playerPort.getInitialState!({ ...K1, playbackId: "pb-2" })).toBeUndefined();

    for (const gen of [2, 3, 4, 5]) {
      vi.spyOn(commands, "playbackSeek").mockResolvedValueOnce(makeOpenedDto({ generation: gen }));
      await playerPort.seek({ key: { ...K1, generation: gen }, positionMs: gen * 100, expectedSessionId: "sess-1" });
    }
    expect(playerPort.getInitialState!(K1)).toBeUndefined();
    expect(playerPort.getInitialState!({ ...K1, generation: 5 })).toBeDefined();
  });

  it("unknown_values_are_dropped_not_guessed", () => {
    const state = mapPlayerState(
      {
        phase: "reconnecting",
        positionMs: 10,
        durationMs: 100,
        variantId: "v-1",
        rate: "r9_9" as never,
        volume: 50,
        muted: true,
        audioTrack: null,
        subtitleTrack: null,
        tracks: [
          { trackId: "t1", kind: "audio", label: "A", language: null, embedded: true },
          { trackId: "t2", kind: "video" as never, label: "Bad", language: null, embedded: true },
        ],
      },
      [
        { variantId: "v-1", label: "原画", selectable: true },
        { variantId: "v-bad", label: "4K" as never, selectable: true },
      ],
    );
    expect(state.phase).toBe("reconnecting");
    expect(state.rate).toBeNull();
    expect(state.variants).toEqual([{ id: "v-1", label: "Original", selectable: true }]);
    expect(state.tracks).toEqual([{ trackId: "t1", kind: "audio", label: "A", embedded: true }]);

    const failed = mapPlayerState({
      phase: { failed: "weirdReason" as never },
      positionMs: 0,
      durationMs: 0,
      variantId: null,
      rate: "r1_5",
      volume: 100,
      muted: false,
      audioTrack: null,
      subtitleTrack: null,
      tracks: [],
    });
    expect(failed.phase).toBe("failed");
    expect(failed.failureKind).toBe("unknown");
    expect(failed.rate).toBe("R1_5");
  });

  it("event_mapping_table", () => {
    const fullState = makeOpenedDto().state;

    expect(mapPlayerEvent({ ...K1, kind: "positionTick", positionMs: 4200, state: fullState })).toEqual({
      ...K1,
      kind: "tick",
      positionMs: 4200,
      durationMs: 60_000,
    });
    expect(
      mapPlayerEvent({ ...K1, kind: "stateChanged", state: { ...fullState, phase: "paused", rate: "r2_0" } }),
    ).toMatchObject({ ...K1, kind: "state", phase: "paused", rate: "R2_0", volume: 80, muted: false });
    expect(mapPlayerEvent({ ...K1, kind: "buffering", positionMs: 4300 })).toEqual({
      ...K1,
      kind: "state",
      phase: "buffering",
      positionMs: 4300,
    });
    expect(
      mapPlayerEvent({
        ...K1,
        kind: "tracksChanged",
        tracks: [{ trackId: "s-2", kind: "subtitle", label: "EN", language: "en", embedded: false }],
        state: { ...fullState, subtitleTrack: "s-2" },
      }),
    ).toEqual({
      ...K1,
      kind: "tracks",
      tracks: [{ trackId: "s-2", kind: "subtitle", label: "EN", language: "en", embedded: false }],
      audioTrackId: "a-1",
      subtitleTrackId: "s-2",
    });
    expect(
      mapPlayerEvent({ ...K1, kind: "failed", state: { ...fullState, phase: { failed: "linkExpired" } } }),
    ).toEqual({ ...K1, kind: "failed", failureKind: "link_expired" });
    expect(mapPlayerEvent({ ...K1, kind: "closed" })).toBeNull();
    expect(mapPlayerEvent({ ...K1, kind: { keepLongEdge: { keep: true } } })).toBeNull();
  });

  it("command_mapping_table", async () => {
    const { playerPort } = createViewerPlaybackAdapter();
    const dto = makeOpenedDto();

    const seekSpy = vi.spyOn(commands, "playbackSeek").mockResolvedValue({ ...dto, state: { ...dto.state, positionMs: 15_000 } });
    expect(await playerPort.seek({ key: K1, positionMs: 15_000, expectedSessionId: "sess-1" })).toEqual({ positionMs: 15_000 });
    expect(seekSpy).toHaveBeenCalledWith({ ...K1, targetPositionMs: 15_000, expectedSessionId: "sess-1" });

    const rateSpy = vi.spyOn(commands, "playbackSetRate").mockResolvedValue({ ...dto, state: { ...dto.state, rate: "r1_5" } });
    expect(await playerPort.setRate({ key: K1, rate: "R1_5", expectedSessionId: "sess-1" })).toEqual({ rate: "R1_5" });
    expect(rateSpy).toHaveBeenCalledWith({ ...K1, rate: "r1_5", expectedSessionId: "sess-1" });

    const volSpy = vi.spyOn(commands, "playbackSetVolume").mockResolvedValue({ ...dto, state: { ...dto.state, volume: 40, muted: true } });
    expect(await playerPort.setVolume({ key: K1, volume: 40, muted: true, expectedSessionId: "sess-1" })).toEqual({ volume: 40, muted: true });
    expect(volSpy).toHaveBeenCalledWith({ ...K1, volume: 40, muted: true, expectedSessionId: "sess-1" });

    const switchSpy = vi.spyOn(commands, "playbackSwitchVariant").mockResolvedValue({ opened: dto, fellBack: { occurred: true, toVariantId: "v-480" } });
    expect(await playerPort.switchVariant({ key: K1, variantId: "v-720", expectedSessionId: "sess-1" })).toEqual({ variantId: "v-480", fellBack: true });
    expect(switchSpy).toHaveBeenCalledWith({ ...K1, variantId: "v-720", expectedSessionId: "sess-1" });

    const trackSpy = vi.spyOn(commands, "playbackSelectTrack").mockResolvedValue({ ...dto, state: { ...dto.state, subtitleTrack: "s-2" } });
    expect(await playerPort.selectTrack({ key: K1, kind: "subtitle", trackId: "s-2", expectedSessionId: "sess-1" })).toEqual({ trackId: "s-2" });
    expect(trackSpy).toHaveBeenCalledWith({ ...K1, kind: "subtitle", trackId: "s-2", expectedSessionId: "sess-1" });

    vi.spyOn(commands, "playbackPickSubtitle").mockResolvedValue({ grantId: "g-1", fileName: "sub.srt", format: "srt" });
    expect(await playerPort.pickSubtitle({ key: K1, expectedSessionId: "sess-1" })).toEqual({ grantId: "g-1", fileName: "sub.srt", trackId: "g-1" });

    vi.spyOn(commands, "playbackRefreshStream").mockResolvedValue(makeOpenedDto({ generation: 2 }));
    const refreshed = await playerPort.refreshStream({ key: K1, expectedSessionId: "sess-1" });
    expect(refreshed.generation).toBe(2);
    expect(refreshed.playerState?.phase).toBe("playing");

    vi.spyOn(commands, "playbackListExternalPlayers").mockResolvedValue({ candidates: [{ appId: "mpv", displayName: "mpv" }] });
    expect(await playerPort.listExternalPlayers({ key: K1, expectedSessionId: "sess-1" })).toEqual([{ id: "mpv", name: "mpv" }]);

    const launchSpy = vi.spyOn(commands, "playbackLaunchExternal").mockResolvedValue({ launched: true });
    expect(await playerPort.launchExternal({ key: K1, playerId: "mpv", expectedSessionId: "sess-1" })).toEqual({ launched: true });
    expect(launchSpy).toHaveBeenCalledWith({ ...K1, appId: "mpv", expectedSessionId: "sess-1" });

    const fsSpy = vi.spyOn(commands, "playbackSetFullscreen").mockResolvedValue({ fullscreen: false });
    expect(await playerPort.setFullscreen!({ key: K1, fullscreen: true, expectedSessionId: "sess-1" })).toEqual({ fullscreen: false });
    expect(fsSpy).toHaveBeenCalledWith({ ...K1, fullscreen: true, expectedSessionId: "sess-1" });

    vi.spyOn(commands, "playbackSeek").mockRejectedValue({ code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" });
    await expect(playerPort.seek({ key: K1, positionMs: -1, expectedSessionId: "sess-1" })).rejects.toMatchObject({ code: "invalid_input" });
  });

  it("refresh_adopts_new_key_and_state", async () => {
    const { playerPort } = createViewerPlaybackAdapter();
    vi.spyOn(commands, "playbackRefreshStream").mockResolvedValue(
      makeOpenedDto({ generation: 4, state: { ...makeOpenedDto().state, phase: "paused", positionMs: 8888 } }),
    );
    const res = await playerPort.refreshStream({ key: { ...K1, generation: 3 }, expectedSessionId: "sess-1" });
    expect(res.generation).toBe(4);
    expect(playerPort.getInitialState!({ ...K1, generation: 4 })).toMatchObject({ phase: "paused", positionMs: 8888 });
  });

  it("pick_cancel_is_null", async () => {
    const { playerPort } = createViewerPlaybackAdapter();
    vi.spyOn(commands, "playbackPickSubtitle").mockResolvedValue(null);
    expect(await playerPort.pickSubtitle({ key: K1, expectedSessionId: "sess-1" })).toBeNull();
  });

  it("image_viewer_mapping_unchanged", () => {
    expect(mapPlaybackEventKind("stateChanged", { phase: "reconnecting" })).toEqual({ kind: "state", state: "loading" });
    const opened = mapOpenedPlayback(makeOpenedDto());
    expect(opened.state).toBe("playing");
    expect(opened.playbackId).toBe("pb-1");
  });

  it("maps opened volume and mute state", () => {
    const dto = makeOpenedDto();
    expect(mapOpenedPlayback({ ...dto, state: { ...dto.state, volume: 37, muted: true } })).toMatchObject({ volume: 37, muted: true });
  });

  it("production_viewer_passes_player_port", () => {
    const src = fs.readFileSync(path.resolve(__dirname, "../../src/viewerMain.tsx"), "utf8");
    expect(src).toMatch(/const\s*\{\s*port\s*,\s*bootstrap\s*,\s*playerPort\s*\}\s*=\s*createViewerPlaybackAdapter\(\)/);
    expect(src).toContain("playerPort={playerPort}");
  });

  it("end_to_end_hook_with_adapter", async () => {
    vi.spyOn(commands, "playbackBootstrap").mockResolvedValue(makeBootstrap(makeOpenedDto({ generation: 1 })));
    vi.spyOn(commands, "playbackEvent").mockResolvedValue(null);
    vi.spyOn(commands, "playbackSeek").mockResolvedValue({ ...makeOpenedDto({ generation: 1 }), state: { ...makeOpenedDto().state, positionMs: 25_000 } });
    vi.spyOn(commands, "playbackSwitchVariant").mockResolvedValue({ opened: makeOpenedDto({ generation: 1 }), fellBack: { occurred: true, toVariantId: "v-480" } });
    vi.spyOn(commands, "playbackRefreshStream").mockResolvedValue(makeOpenedDto({ generation: 2, state: { ...makeOpenedDto().state, phase: "playing", positionMs: 25_000 } }));
    const closeSpy = vi.spyOn(commands, "playbackClose").mockResolvedValue({ closed: true });

    const { port, playerPort } = createViewerPlaybackAdapter();
    const { result } = renderHook(() => usePlayerSession({ port, playerPort, entryId: "v-1", sessionId: "sess-1" }));

    await waitFor(() => expect(result.current.currentKey?.generation).toBe(1));
    expect(result.current.playerState.phase).toBe("playing");

    act(() => mockChannels[0]!.onmessage({ ...K1, kind: "positionTick", positionMs: 4500 }));
    expect(result.current.playerState.positionMs).toBe(4500);

    await act(async () => { await result.current.seekTo(25_000); });
    expect(result.current.playerState.positionMs).toBe(25_000);

    await act(async () => { await result.current.switchVariant("v-720"); });
    expect(result.current.qualityFallbackOpen).toBe(true);

    act(() => mockChannels[0]!.onmessage({ ...K1, kind: "failed", state: { ...makeOpenedDto().state, phase: { failed: "linkExpired" } } }));
    expect(result.current.playerState.phase).toBe("failed");
    expect(result.current.playerState.failureKind).toBe("link_expired");

    await act(async () => { await result.current.refreshStream(); });
    await waitFor(() => expect(result.current.currentKey?.generation).toBe(2));
    expect(result.current.playerState.phase).toBe("playing");

    await act(async () => { await result.current.closeViewer(); });
    expect(closeSpy).toHaveBeenCalledTimes(1);
  });

  it("listener_exception_is_isolated", () => {
    vi.spyOn(commands, "playbackEvent").mockResolvedValue(null);
    const { port, playerPort } = createViewerPlaybackAdapter();
    const r1: PlayerEvent[] = [];
    const r2: PlayerEvent[] = [];
    const u1 = port.subscribeEvents(K1, () => { throw new Error("boom-1"); });
    const u2 = playerPort.subscribePlayerEvents!(K1, (e) => r1.push(e));
    mockChannels[0]!.onmessage({ ...K1, kind: "positionTick", positionMs: 111 });
    u1(); u2();
    const u3 = playerPort.subscribePlayerEvents!(K1, (e) => r2.push(e));
    const u4 = port.subscribeEvents(K1, () => { throw new Error("boom-2"); });
    mockChannels[1]!.onmessage({ ...K1, kind: "positionTick", positionMs: 222 });
    u3(); u4();
    expect(r1).toHaveLength(1);
    expect(r2).toHaveLength(1);
  });
});

describe("server subtitle port mapping", () => {
  afterEach(() => vi.restoreAllMocks());

  it("passes the session key and match id and maps the grant to a track", async () => {
    const list = vi.spyOn(commands, "playbackListServerSubtitles").mockResolvedValue({
      matches: [{ matchId: "match-1", name: "movie.chs", ext: "ass" }],
    });
    const load = vi.spyOn(commands, "playbackLoadServerSubtitle").mockResolvedValue({
      grantId: "sub-7",
      fileName: "movie.chs.ass",
      format: "ass",
    });
    const { playerPort } = createViewerPlaybackAdapter();
    const key = { playbackId: "pb-1", windowId: "viewer-a", generation: 1 };

    await expect(playerPort!.listServerSubtitles!({ key, expectedSessionId: "s1" })).resolves.toEqual([
      { matchId: "match-1", name: "movie.chs", ext: "ass" },
    ]);
    await expect(
      playerPort!.loadServerSubtitle!({ key, matchId: "match-1", expectedSessionId: "s1" }),
    ).resolves.toEqual({ grantId: "sub-7", fileName: "movie.chs.ass", trackId: "sub-7" });
    expect(list).toHaveBeenCalledWith({ ...key, expectedSessionId: "s1" });
    expect(load).toHaveBeenCalledWith({ ...key, matchId: "match-1", expectedSessionId: "s1" });
  });
});
