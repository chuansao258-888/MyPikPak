import type { FilmQueue, PlaybackEventDto, PlaybackSessionKey, ViewerLoadStatus } from "./types";

export function isSamePlaybackKey(
  a: PlaybackSessionKey | null | undefined,
  b: PlaybackSessionKey | null | undefined,
): boolean {
  return Boolean(
    a &&
      b &&
      a.playbackId === b.playbackId &&
      a.windowId === b.windowId &&
      a.generation === b.generation,
  );
}

export function keyToken(key: PlaybackSessionKey): string {
  return `${key.playbackId}:${key.windowId}:${key.generation}`;
}

export type EventDisposition =
  | { ignore: true }
  | {
      ignore: false;
      adoptedKey: PlaybackSessionKey | null;
      shouldRefetchImage: boolean;
      keepLongEdge?: boolean;
      film?: FilmQueue;
      failed?: boolean;
    };

export function evaluatePlaybackEvent(
  active: PlaybackSessionKey | null,
  event: PlaybackEventDto,
  currentLoadStatus: ViewerLoadStatus,
): EventDisposition {
  if (
    !active ||
    event.playbackId !== active.playbackId ||
    event.windowId !== active.windowId ||
    event.generation < active.generation
  ) {
    return { ignore: true };
  }

  const adoptedKey =
    event.generation > active.generation
      ? {
          playbackId: event.playbackId,
          windowId: event.windowId,
          generation: event.generation,
        }
      : null;

  const isFailedEvent = event.kind === "failed" || event.state === "failed";
  const shouldRefetchImage =
    adoptedKey !== null &&
    (currentLoadStatus === "failed" || currentLoadStatus === "unsupported") &&
    !isFailedEvent;

  return {
    ignore: false,
    adoptedKey,
    shouldRefetchImage,
    keepLongEdge:
      event.kind === "keepLongEdge" && typeof event.keep === "boolean"
        ? event.keep
        : undefined,
    film: event.kind === "filmChanged" ? event.film : undefined,
    failed: isFailedEvent,
  };
}
