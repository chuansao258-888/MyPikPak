import type { OpenedPlayback, PlaybackSessionKey } from "../../viewer";
import type { SubtitleAiPort } from "../subtitleAi/types";

export type PlaybackRate = "R0_5" | "R1_0" | "R1_25" | "R1_5" | "R2_0" | "R3_0";

export type VariantLabel = "Original" | "P720" | "P480";

export interface MediaVariant {
  id: string;
  label: VariantLabel;
  selectable: boolean;
}

export type TrackKind = "audio" | "subtitle";

export interface MediaTrack {
  trackId: string;
  kind: TrackKind;
  label: string;
  language?: string;
  embedded: boolean;
}

export type PlayerPhase =
  | "loading"
  | "playing"
  | "paused"
  | "buffering"
  | "reconnecting"
  | "ended"
  | "failed";

export type PlayerFailureKind =
  | "link_expired"
  | "network_failed"
  | "media_unavailable"
  | "subtitle_unavailable"
  | "quality_fallback"
  | "unknown";

export interface PlayerState {
  phase: PlayerPhase;
  positionMs: number;
  durationMs: number;
  variantId: string;
  variants: MediaVariant[];
  rate: PlaybackRate | null;
  volume: number | null;
  muted: boolean;
  fullscreen?: boolean;
  tracks: MediaTrack[];
  audioTrackId?: string;
  subtitleTrackId?: string;
  resumeFromMs?: number | null;
  failureKind?: PlayerFailureKind;
}

export interface ExternalPlayer {
  id: string;
  name: string;
}

/** A server subtitle library hit. `matchId` is valid for one session generation. */
export interface ServerSubtitle {
  matchId: string;
  name: string;
  ext: string;
}

export interface SubtitleStyle {
  position: "bottom" | "top";
  size: "small" | "medium" | "large";
  timingOffsetMs: number;
}

export type PlayerEvent =
  | {
      kind: "tick";
      playbackId: string;
      windowId: string;
      generation: number;
      positionMs: number;
      durationMs?: number;
    }
  | {
      kind: "state";
      playbackId: string;
      windowId: string;
      generation: number;
      phase: PlayerPhase;
      positionMs?: number;
      durationMs?: number;
      variantId?: string;
      rate?: PlaybackRate;
      volume?: number;
      muted?: boolean;
      audioTrackId?: string | null;
      subtitleTrackId?: string | null;
      tracks?: MediaTrack[];
    }
  | {
      kind: "failed";
      playbackId: string;
      windowId: string;
      generation: number;
      failureKind: PlayerFailureKind;
      message?: string;
    }
  | {
      kind: "ended";
      playbackId: string;
      windowId: string;
      generation: number;
      positionMs?: number;
    }
  | {
      kind: "tracks";
      playbackId: string;
      windowId: string;
      generation: number;
      tracks: MediaTrack[];
      audioTrackId?: string;
      subtitleTrackId?: string;
    };

export interface PlayerPort {
  getInitialState?(key: PlaybackSessionKey): PlayerState | undefined;
  notifyCoverHidden?(): void;
  seek(input: {
    key: PlaybackSessionKey;
    positionMs: number;
    expectedSessionId: string;
  }): Promise<{ positionMs: number }>;
  setRate(input: {
    key: PlaybackSessionKey;
    rate: PlaybackRate;
    expectedSessionId: string;
  }): Promise<{ rate: PlaybackRate }>;
  setVolume(input: {
    key: PlaybackSessionKey;
    volume: number;
    muted: boolean;
    expectedSessionId: string;
  }): Promise<{ volume: number; muted: boolean }>;
  switchVariant(input: {
    key: PlaybackSessionKey;
    variantId: string;
    expectedSessionId: string;
  }): Promise<{ variantId: string; fellBack?: boolean }>;
  selectTrack(input: {
    key: PlaybackSessionKey;
    kind: TrackKind;
    trackId: string | null;
    expectedSessionId: string;
  }): Promise<{ trackId?: string }>;
  pickSubtitle(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<{ grantId: string; fileName: string; trackId: string } | null>;
  subtitleCandidates?(input: SubtitleSessionInput): Promise<SubtitleCandidates>;
  selectSubtitleCandidate?(input: SubtitleSessionInput & { candidateId: string | null }): Promise<void>;
  /** SAI: absent while the backend does not offer it; 「AI 翻译」 stays hidden then. */
  subtitleAi?: SubtitleAiPort;
  /** Absent on ports without server subtitle matching; the section stays hidden. */
  listServerSubtitles?(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<ServerSubtitle[]>;
  loadServerSubtitle?(input: {
    key: PlaybackSessionKey;
    matchId: string;
    expectedSessionId: string;
  }): Promise<{ grantId: string; fileName: string; trackId: string }>;
  refreshStream(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<OpenedPlayback & { playerState?: PlayerState }>;
  /** FB-12: same-grant reconnect from the network failure card (not a link refresh). */
  reconnectStream?(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<OpenedPlayback & { playerState?: PlayerState }>;
  listExternalPlayers(input: {
    key: PlaybackSessionKey;
    expectedSessionId: string;
  }): Promise<ExternalPlayer[]>;
  launchExternal(input: {
    key: PlaybackSessionKey;
    playerId: string;
    expectedSessionId: string;
  }): Promise<{ launched: boolean }>;
  subscribePlayerEvents?(
    key: PlaybackSessionKey,
    listener: (event: PlayerEvent) => void,
    onError?: (error: unknown) => void,
  ): () => void;
  setSubtitleStyle?(input: {
    key: PlaybackSessionKey;
    style: SubtitleStyle;
    expectedSessionId: string;
  }): Promise<void>;
  setFullscreen?(input: {
    key: PlaybackSessionKey;
    fullscreen: boolean;
    expectedSessionId: string;
  }): Promise<{ fullscreen: boolean }>;
}

export interface SubtitleSessionInput {
  key: PlaybackSessionKey;
  expectedSessionId: string;
}

export type SubtitleCandidates = {
  origin: "auto" | "user" | "remembered";
  groups: {
    source: "embedded" | "cloud" | "server" | "local" | "ai";
    items: {
      candidateId: string;
      label: string;
      lang: string | null;
      forced: boolean;
      selected: boolean;
      notice: string | null;
    }[];
  }[];
};

export type PlayerMenuKind = "quality" | "rate" | "settings" | null;
export type PlayerSettingsTab = "subtitle" | "sound";
