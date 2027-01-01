import { Channel } from "@tauri-apps/api/core";
import type { PlayerPort, PlayerState } from "../features/player";
import type { OpenedPlayback, PlaybackSessionKey } from "../features/viewer";
import { callIpc } from "./client";
import { commands } from "./commands";
import { type OpenedPlaybackDto_Deserialize, type OpenedPlaybackDto_Serialize, type PlaybackEventDto_Deserialize } from "./generated/bindings";
import { sendPlaybackTimelineMark } from "./playbackTimeline";
import {
  UI_TO_IPC_RATE,
  mapPlaybackRate,
  mapPlayerEvent,
  mapPlayerState,
  sessionKeyId,
} from "./playerMappers";
import { createSubtitleAiPort } from "./subtitleAiPlayerSeam";

export { mapPlayerEvent, mapPlayerState } from "./playerMappers";

type AnyOpenedPlaybackDto = OpenedPlaybackDto_Serialize | OpenedPlaybackDto_Deserialize;

export interface PlayerStateCache {
  setFromOpened(dto: AnyOpenedPlaybackDto): void;
  get(key: PlaybackSessionKey): PlayerState | undefined;
}

export function createPlayerStateCache(maxEntries = 4): PlayerStateCache {
  const entries = new Map<string, PlayerState>();

  return {
    setFromOpened(dto) {
      const id = sessionKeyId({
        playbackId: dto.playbackId,
        windowId: dto.windowId,
        generation: dto.generation,
      });
      const mapped = mapPlayerState(dto.state, dto.variants, dto.resumeFromMs);
      if (entries.has(id)) entries.delete(id);
      entries.set(id, mapped);
      while (entries.size > maxEntries) {
        const oldestKey = entries.keys().next().value;
        if (oldestKey === undefined) break;
        entries.delete(oldestKey);
      }
    },
    get(key) {
      return entries.get(sessionKeyId(key));
    },
  };
}

interface ListenerEntry {
  onEvent: (raw: PlaybackEventDto_Deserialize) => void;
  onError?: (error: unknown) => void;
}

interface ChannelEntry {
  key: PlaybackSessionKey;
  highestGen: number;
  channel: Channel<PlaybackEventDto_Deserialize>;
  listeners: Map<symbol, ListenerEntry>;
  closed: boolean;
}

export interface PlaybackEventMultiplexer {
  subscribe(
    key: PlaybackSessionKey,
    onEvent: (raw: PlaybackEventDto_Deserialize) => void,
    onError?: (error: unknown) => void,
  ): () => void;
}

export function createPlaybackEventMultiplexer(getSessionId: () => string): PlaybackEventMultiplexer {
  const channels = new Map<string, ChannelEntry>();

  return {
    subscribe(key, onEvent, onError) {
      const id = sessionKeyId(key);
      let entry = channels.get(id);

      if (!entry) {
        const listeners = new Map<symbol, ListenerEntry>();
        const channel = new Channel<PlaybackEventDto_Deserialize>((raw) => {
          const current = channels.get(id);
          if (!current || current !== entry || current.closed) return;
          if (
            raw.playbackId !== current.key.playbackId ||
            raw.windowId !== current.key.windowId ||
            raw.generation < current.highestGen
          ) {
            return;
          }
          current.highestGen = raw.generation;
          for (const listener of Array.from(current.listeners.values())) {
            try {
              listener.onEvent(raw);
            } catch {
              // Isolate listener exceptions so other subscribers still receive events.
            }
          }
        });

        entry = { key, highestGen: key.generation, channel, listeners, closed: false };
        channels.set(id, entry);

        void callIpc("playback_event", () =>
          commands.playbackEvent({ ...key, expectedSessionId: getSessionId() }, channel)).catch((err) => {
          const current = channels.get(id);
          if (!current || current !== entry || current.closed) return;
          const activeListeners = Array.from(current.listeners.values());
          current.closed = true;
          current.channel.onmessage = () => {};
          channels.delete(id);
          for (const listener of activeListeners) {
            try {
              listener.onError?.(err);
            } catch {
              // Isolate listener error handler exceptions.
            }
          }
        });
      }

      const token = Symbol();
      entry.listeners.set(token, { onEvent, onError });
      const activeEntry = entry;
      let unsubscribed = false;

      return () => {
        if (unsubscribed) return;
        unsubscribed = true;
        activeEntry.listeners.delete(token);
        if (activeEntry.listeners.size === 0 && !activeEntry.closed) {
          activeEntry.closed = true;
          activeEntry.channel.onmessage = () => {};
          if (channels.get(id) === activeEntry) channels.delete(id);
        }
      };
    },
  };
}

export interface CreatePlayerPortDeps {
  multiplexer: PlaybackEventMultiplexer;
  stateCache: PlayerStateCache;
  setSessionId?: (expectedSessionId: string) => void;
  mapOpened: (dto: AnyOpenedPlaybackDto) => OpenedPlayback;
}

export function createPlayerPort({
  multiplexer,
  stateCache,
  setSessionId,
  mapOpened,
}: CreatePlayerPortDeps): PlayerPort {
  const adoptStreamRestart = async (key: PlaybackSessionKey, expectedSessionId: string) => {
    setSessionId?.(expectedSessionId);
    // FB-12: the backend routes a NetworkFailed session to the same-grant
    // reconnect and a LinkExpired session to the fresh-grant refresh.
    const dto = await callIpc("playback_refresh_stream", () => commands.playbackRefreshStream({ ...key, expectedSessionId }));
    stateCache.setFromOpened(dto);
    return {
      ...mapOpened(dto),
      playerState: mapPlayerState(dto.state, dto.variants, dto.resumeFromMs),
    };
  };
  return {
    subtitleAi: createSubtitleAiPort(setSessionId),
    getInitialState(key) {
      return stateCache.get(key);
    },
    notifyCoverHidden() {
      sendPlaybackTimelineMark("cover_hidden");
    },
    async seek({ key, positionMs, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const dto = await callIpc("playback_seek", () =>
        commands.playbackSeek({ ...key, targetPositionMs: positionMs, expectedSessionId }));
      stateCache.setFromOpened(dto);
      return { positionMs: dto.state.positionMs };
    },
    async setRate({ key, rate, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const dto = await callIpc("playback_set_rate", () =>
        commands.playbackSetRate({ ...key, rate: UI_TO_IPC_RATE[rate], expectedSessionId }));
      stateCache.setFromOpened(dto);
      return { rate: mapPlaybackRate(dto.state.rate) ?? rate };
    },
    async setVolume({ key, volume, muted, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const dto = await callIpc("playback_set_volume", () =>
        commands.playbackSetVolume({ ...key, volume, muted, expectedSessionId }));
      stateCache.setFromOpened(dto);
      return { volume: dto.state.volume, muted: dto.state.muted };
    },
    async switchVariant({ key, variantId, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const res = await callIpc("playback_switch_variant", () =>
        commands.playbackSwitchVariant({ ...key, variantId, expectedSessionId }));
      stateCache.setFromOpened(res.opened);
      return { variantId: res.fellBack.toVariantId, fellBack: res.fellBack.occurred };
    },
    async selectTrack({ key, kind, trackId, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const dto = await callIpc("playback_select_track", () =>
        commands.playbackSelectTrack({ ...key, kind, trackId, expectedSessionId }));
      stateCache.setFromOpened(dto);
      const selected = kind === "audio" ? dto.state.audioTrack : dto.state.subtitleTrack;
      return selected ? { trackId: selected } : {};
    },
    async pickSubtitle({ key, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const res = await callIpc("playback_pick_subtitle", () => commands.playbackPickSubtitle({ ...key, expectedSessionId }));
      return res ? { grantId: res.grantId, fileName: res.fileName, trackId: res.grantId } : null;
    },
    async listServerSubtitles({ key, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const res = await callIpc("playback_list_server_subtitles", () =>
        commands.playbackListServerSubtitles({ ...key, expectedSessionId }));
      return res.matches.map(({ matchId, name, ext }) => ({ matchId, name, ext }));
    },
    async subtitleCandidates({ key, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      return callIpc("playback_subtitle_candidates", () => commands.playbackSubtitleCandidates({ ...key, expectedSessionId }));
    },
    async selectSubtitleCandidate({ key, candidateId, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      await callIpc("playback_select_subtitle_candidate", () => commands.playbackSelectSubtitleCandidate({ ...key, expectedSessionId }, candidateId));
    },
    async loadServerSubtitle({ key, matchId, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const res = await callIpc("playback_load_server_subtitle", () =>
        commands.playbackLoadServerSubtitle({ ...key, matchId, expectedSessionId }));
      return { grantId: res.grantId, fileName: res.fileName, trackId: res.grantId };
    },
    async refreshStream({ key, expectedSessionId }) {
      return adoptStreamRestart(key, expectedSessionId);
    },
    async reconnectStream({ key, expectedSessionId }) {
      return adoptStreamRestart(key, expectedSessionId);
    },
    async listExternalPlayers({ key, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      const res = await callIpc("playback_list_external_players", () =>
        commands.playbackListExternalPlayers({ ...key, expectedSessionId }));
      return res.candidates.map((c) => ({ id: c.appId, name: c.displayName }));
    },
    async launchExternal({ key, playerId, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      return callIpc("playback_launch_external", () =>
        commands.playbackLaunchExternal({ ...key, appId: playerId, expectedSessionId }));
    },
    async setFullscreen({ key, fullscreen, expectedSessionId }) {
      setSessionId?.(expectedSessionId);
      return callIpc("playback_set_fullscreen", () =>
        commands.playbackSetFullscreen({ ...key, fullscreen, expectedSessionId }));
    },
    subscribePlayerEvents(key, listener, onError) {
      return multiplexer.subscribe(
        key,
        (raw) => {
          const evt = mapPlayerEvent(raw);
          if (evt) listener(evt);
        },
        onError,
      );
    },
  };
}
