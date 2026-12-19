import type {
  MediaTrack,
  MediaVariant,
  PlaybackRate,
  PlayerEvent,
  PlayerFailureKind,
  PlayerPhase,
  PlayerState,
  TrackKind,
  VariantLabel,
} from "../features/player";
import type { PlaybackSessionKey } from "../features/viewer";
import type {
  MediaTrack_Deserialize,
  MediaTrack_Serialize,
  MediaVariant as IpcMediaVariant,
  PlaybackEventDto_Deserialize,
  PlaybackRate as IpcPlaybackRate,
  PlaybackStateDto_Deserialize,
  PlaybackStateDto_Serialize,
} from "./generated/bindings";

export type AnyPlaybackStateDto = PlaybackStateDto_Serialize | PlaybackStateDto_Deserialize;
export type AnyMediaTrackDto = MediaTrack_Serialize | MediaTrack_Deserialize;

const IPC_TO_UI_RATE: Record<IpcPlaybackRate, PlaybackRate> = {
  r0_5: "R0_5",
  r1_0: "R1_0",
  r1_25: "R1_25",
  r1_5: "R1_5",
  r2_0: "R2_0",
  r3_0: "R3_0",
};

export const UI_TO_IPC_RATE: Record<PlaybackRate, IpcPlaybackRate> = {
  R0_5: "r0_5",
  R1_0: "r1_0",
  R1_25: "r1_25",
  R1_5: "r1_5",
  R2_0: "r2_0",
  R3_0: "r3_0",
};

const VARIANT_LABEL_MAP: Record<string, VariantLabel> = {
  "\u539f\u753b": "Original",
  "720p": "P720",
  "480p": "P480",
};

const FAILURE_KIND_MAP: Record<string, PlayerFailureKind> = {
  linkExpired: "link_expired",
  networkFailed: "network_failed",
  subtitleUnavailable: "subtitle_unavailable",
  qualityFallback: "quality_fallback",
  mediaUnavailable: "media_unavailable",
};

export function sessionKeyId(key: PlaybackSessionKey): string {
  return `${key.playbackId}\0${key.windowId}\0${key.generation}`;
}

export function mapPlaybackRate(rate: unknown): PlaybackRate | null {
  if (typeof rate !== "string") return null;
  return Object.prototype.hasOwnProperty.call(IPC_TO_UI_RATE, rate)
    ? IPC_TO_UI_RATE[rate as IpcPlaybackRate]
    : null;
}

export function mapVariantLabel(label: unknown): VariantLabel | null {
  if (typeof label !== "string") return null;
  return Object.prototype.hasOwnProperty.call(VARIANT_LABEL_MAP, label)
    ? (VARIANT_LABEL_MAP[label] ?? null)
    : null;
}

export function mapVariants(variants: readonly IpcMediaVariant[] | undefined): MediaVariant[] {
  if (!Array.isArray(variants)) return [];
  const result: MediaVariant[] = [];
  for (const variant of variants) {
    const label = mapVariantLabel(variant.label);
    if (!label) continue;
    result.push({ id: variant.variantId, label, selectable: Boolean(variant.selectable) });
  }
  return result;
}

export function mapTrackKind(kind: unknown): TrackKind | null {
  return kind === "audio" || kind === "subtitle" ? kind : null;
}

export function mapTracks(tracks: readonly AnyMediaTrackDto[] | undefined | null): MediaTrack[] {
  if (!Array.isArray(tracks)) return [];
  const result: MediaTrack[] = [];
  for (const track of tracks) {
    const kind = mapTrackKind(track.kind);
    if (!kind) continue;
    result.push({
      trackId: track.trackId,
      kind,
      label: track.label,
      ...(track.language != null ? { language: track.language } : {}),
      embedded: Boolean(track.embedded),
    });
  }
  return result;
}

export function mapFailureKind(failure: unknown): PlayerFailureKind {
  if (typeof failure !== "string") return "unknown";
  return Object.prototype.hasOwnProperty.call(FAILURE_KIND_MAP, failure)
    ? (FAILURE_KIND_MAP[failure] ?? "unknown")
    : "unknown";
}

export function mapPlayerPhase(phase: unknown): { phase: PlayerPhase; failureKind?: PlayerFailureKind } {
  if (typeof phase === "object" && phase !== null && "failed" in phase) {
    return { phase: "failed", failureKind: mapFailureKind((phase as { failed: unknown }).failed) };
  }
  switch (phase) {
    case "loading":
    case "playing":
    case "paused":
    case "buffering":
    case "reconnecting":
    case "ended":
      return { phase };
    default:
      return { phase: "loading" };
  }
}

export function mapPlayerState(
  dto: AnyPlaybackStateDto,
  variantsDto?: readonly IpcMediaVariant[],
  resumeFromMs?: number | null,
): PlayerState {
  const { phase, failureKind } = mapPlayerPhase(dto.phase);
  const rate = mapPlaybackRate(dto.rate);
  const volume = typeof dto.volume === "number" && Number.isFinite(dto.volume) ? dto.volume : null;
  return {
    phase,
    positionMs: dto.positionMs,
    durationMs: dto.durationMs,
    variantId: dto.variantId ?? "",
    variants: mapVariants(variantsDto),
    rate,
    volume,
    muted: Boolean(dto.muted),
    tracks: mapTracks(dto.tracks),
    ...(dto.audioTrack ? { audioTrackId: dto.audioTrack } : {}),
    ...(dto.subtitleTrack ? { subtitleTrackId: dto.subtitleTrack } : {}),
    ...(resumeFromMs !== undefined ? { resumeFromMs } : {}),
    ...(failureKind ? { failureKind } : {}),
  };
}

export function mapPlayerEvent(raw: PlaybackEventDto_Deserialize): PlayerEvent | null {
  const base = { playbackId: raw.playbackId, windowId: raw.windowId, generation: raw.generation };

  if (raw.kind === "positionTick") {
    const positionMs = raw.positionMs ?? raw.state?.positionMs;
    if (typeof positionMs !== "number") return null;
    return {
      ...base,
      kind: "tick",
      positionMs,
      ...(raw.state?.durationMs !== undefined ? { durationMs: raw.state.durationMs } : {}),
    };
  }

  if (raw.kind === "failed") {
    const phaseInfo = raw.state ? mapPlayerPhase(raw.state.phase) : undefined;
    return { ...base, kind: "failed", failureKind: phaseInfo?.failureKind ?? "unknown" };
  }

  if (raw.kind === "tracksChanged") {
    return {
      ...base,
      kind: "tracks",
      tracks: mapTracks(raw.tracks ?? raw.state?.tracks),
      ...(raw.state?.audioTrack ? { audioTrackId: raw.state.audioTrack } : {}),
      ...(raw.state?.subtitleTrack ? { subtitleTrackId: raw.state.subtitleTrack } : {}),
    };
  }

  if (raw.kind === "stateChanged" || raw.kind === "buffering") {
    if (!raw.state) {
      if (raw.kind !== "buffering") return null;
      return {
        ...base,
        kind: "state",
        phase: "buffering",
        ...(raw.positionMs != null ? { positionMs: raw.positionMs } : {}),
      };
    }

    const { phase, failureKind } = mapPlayerPhase(raw.state.phase);
    if (phase === "failed") return { ...base, kind: "failed", failureKind: failureKind ?? "unknown" };
    if (phase === "ended") return { ...base, kind: "ended", positionMs: raw.state.positionMs };

    const mappedRate = mapPlaybackRate(raw.state.rate);
    return {
      ...base,
      kind: "state",
      phase,
      positionMs: raw.state.positionMs,
      durationMs: raw.state.durationMs,
      ...(raw.state.variantId ? { variantId: raw.state.variantId } : {}),
      ...(mappedRate ? { rate: mappedRate } : {}),
      ...(typeof raw.state.volume === "number" && Number.isFinite(raw.state.volume)
        ? { volume: raw.state.volume }
        : {}),
      muted: Boolean(raw.state.muted),
      audioTrackId: raw.state.audioTrack ?? null,
      subtitleTrackId: raw.state.subtitleTrack ?? null,
      tracks: mapTracks(raw.state.tracks),
    };
  }

  return null;
}
