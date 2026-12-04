import { useEffect, useRef, useState } from "react";
import { peekThumbnail, type OpenedPlayback, type PlaybackPort } from "../../viewer";
import type { FilmControlPendingNav } from "./useFilmControlQueue";

export interface UseSwitchPosterOptions {
  target: FilmControlPendingNav | null;
  port: PlaybackPort;
  sessionId: string;
  opened: OpenedPlayback | null;
}

// VWR-B16 poster, best effort: the cover never waits on this. First try the
// filmstrip cache (owned there, read-only here); otherwise read a SIZE_LARGE
// thumbnail through the port and own the result until superseded or unmounted.
export function useSwitchPoster({ target, port, sessionId, opened }: UseSwitchPosterOptions): string | null {
  const [coldPoster, setColdPoster] = useState<{ targetEntryId: string; url: string } | null>(null);
  const ownedUrlRef = useRef<string | null>(null);
  const activeTargetRef = useRef<string | null>(null);
  const portRef = useRef(port);
  portRef.current = port;
  const openedRef = useRef(opened);
  openedRef.current = opened;

  const targetEntryId = target?.targetEntryId ?? null;
  const peeked = targetEntryId ? peekThumbnail(targetEntryId) : null;

  useEffect(() => {
    if (ownedUrlRef.current !== null) {
      portRef.current.release?.(ownedUrlRef.current);
      ownedUrlRef.current = null;
    }
    activeTargetRef.current = targetEntryId;
    if (!targetEntryId || peeked) {
      setColdPoster(null);
      return;
    }
    const current = openedRef.current;
    if (!current) {
      setColdPoster(null);
      return;
    }
    const key = {
      playbackId: current.playbackId,
      windowId: current.windowId,
      generation: current.generation,
    };
    const reqTarget = targetEntryId;
    void portRef.current
      .readThumbnail({ key, entryId: reqTarget, expectedSessionId: sessionId, large: true })
      .then((res) => {
        if (activeTargetRef.current !== reqTarget) {
          // Arrived after supersession: still ours to release.
          portRef.current.release?.(res.blobUrl);
          return;
        }
        ownedUrlRef.current = res.blobUrl;
        setColdPoster({ targetEntryId: reqTarget, url: res.blobUrl });
      })
      .catch(() => {
        if (activeTargetRef.current === reqTarget) setColdPoster(null);
      });
  }, [targetEntryId, peeked, sessionId]);

  useEffect(() => {
    return () => {
      activeTargetRef.current = null;
      if (ownedUrlRef.current !== null) {
        portRef.current.release?.(ownedUrlRef.current);
        ownedUrlRef.current = null;
      }
    };
  }, []);

  if (!targetEntryId) return null;
  if (peeked) return peeked;
  return coldPoster && coldPoster.targetEntryId === targetEntryId ? coldPoster.url : null;
}
