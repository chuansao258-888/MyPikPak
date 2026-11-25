import type { MediaTrack, PlaybackRate, PlayerEvent, PlayerFailureKind, PlayerPhase, PlayerState } from "./types";

export function createDefaultPlayerState(phase: PlayerPhase = "loading"): PlayerState {
  return {
    phase,
    positionMs: 0,
    durationMs: 0,
    variantId: "",
    variants: [],
    rate: null,
    volume: null,
    muted: false,
    fullscreen: false,
    tracks: [],
  };
}

export type PlayerStateAction =
  | { type: "hydrate"; state: PlayerState }
  | { type: "set_phase"; phase: PlayerPhase; failureKind?: PlayerFailureKind }
  | { type: "set_position"; positionMs: number }
  | { type: "set_rate"; rate: PlaybackRate }
  | { type: "set_volume"; volume: number | null; muted: boolean }
  | { type: "set_variant"; variantId: string }
  | { type: "set_fullscreen"; fullscreen: boolean }
  | { type: "set_audio_track"; trackId: string | undefined }
  | { type: "set_subtitle_track"; trackId: string | undefined }
  | { type: "add_subtitle_track"; track: MediaTrack }
  | { type: "dismiss_resume" }
  | { type: "apply_event"; event: PlayerEvent };

export function playerStateReducer(state: PlayerState, action: PlayerStateAction): PlayerState {
  switch (action.type) {
    case "hydrate":
      return action.state;
    case "set_phase":
      return {
        ...state,
        phase: action.phase,
        failureKind: action.phase === "failed" ? action.failureKind : undefined,
      };
    case "set_position":
      return {
        ...state,
        positionMs: Math.max(0, Math.min(action.positionMs, state.durationMs || action.positionMs)),
      };
    case "set_rate":
      return { ...state, rate: action.rate };
    case "set_volume":
      return {
        ...state,
        volume: action.volume === null ? null : Math.max(0, Math.min(100, Math.round(action.volume))),
        muted: action.muted,
      };
    case "set_variant":
      return { ...state, variantId: action.variantId };
    case "set_fullscreen":
      return { ...state, fullscreen: action.fullscreen };
    case "set_audio_track":
      return { ...state, audioTrackId: action.trackId };
    case "set_subtitle_track":
      return { ...state, subtitleTrackId: action.trackId };
    case "add_subtitle_track": {
      const exists = state.tracks.some((t) => t.trackId === action.track.trackId);
      return {
        ...state,
        tracks: exists ? state.tracks : [...state.tracks, action.track],
        subtitleTrackId: action.track.trackId,
      };
    }
    case "dismiss_resume":
      return { ...state, resumeFromMs: null };
    case "apply_event": {
      const evt = action.event;
      if (evt.kind === "tick") {
        return {
          ...state,
          positionMs: evt.positionMs,
          durationMs: evt.durationMs ?? state.durationMs,
        };
      }
      if (evt.kind === "state") {
        return {
          ...state,
          phase: evt.phase,
          positionMs: evt.positionMs ?? state.positionMs,
          durationMs: evt.durationMs ?? state.durationMs,
          variantId: evt.variantId ?? state.variantId,
          rate: evt.rate ?? state.rate,
          volume: evt.volume ?? state.volume,
          muted: evt.muted ?? state.muted,
          audioTrackId: evt.audioTrackId === null ? undefined : (evt.audioTrackId ?? state.audioTrackId),
          subtitleTrackId:
            evt.subtitleTrackId === null ? undefined : (evt.subtitleTrackId ?? state.subtitleTrackId),
          tracks: evt.tracks ?? state.tracks,
          failureKind: evt.phase === "failed" ? state.failureKind : undefined,
        };
      }
      if (evt.kind === "failed") {
        return {
          ...state,
          phase: "failed",
          failureKind: evt.failureKind,
        };
      }
      if (evt.kind === "ended") {
        return {
          ...state,
          phase: "ended",
          positionMs: evt.positionMs ?? state.durationMs,
        };
      }
      if (evt.kind === "tracks") {
        return {
          ...state,
          tracks: evt.tracks,
          audioTrackId: evt.audioTrackId,
          subtitleTrackId: evt.subtitleTrackId,
        };
      }
      return state;
    }
  }
}
