import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import { isSamePlaybackKey, keyToken, type PlaybackSessionKey } from "../../viewer";
import type { PlayerPort, SubtitleCandidates } from "../state/types";

export function useSubtitleCandidates(
  currentKey: PlaybackSessionKey | null,
  playerPortRef: MutableRefObject<PlayerPort | undefined>,
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>,
  activeSessionIdRef: MutableRefObject<string>,
  mountedRef: MutableRefObject<boolean>,
  visible: boolean,
  trackId?: string,
) {
  const token = currentKey ? keyToken(currentKey) : null;
  const [view, setView] = useState<{ token: string; data: SubtitleCandidates } | null>(null);
  const [failedSelection, setFailedSelection] = useState<{ token: string; id: string | null } | null>(null);
  const revision = useRef(0);
  const refresh = useCallback(async () => {
    const key = activeKeyRef.current;
    const port = playerPortRef.current;
    if (!key || !port?.subtitleCandidates) return;
    const request = ++revision.current;
    const expectedSessionId = activeSessionIdRef.current;
    try {
      const data = await port.subtitleCandidates({ key, expectedSessionId });
      if (mountedRef.current && request === revision.current &&
          activeSessionIdRef.current === expectedSessionId && isSamePlaybackKey(activeKeyRef.current, key)) {
        setView({ token: keyToken(key), data });
      }
    } catch {
      // A switch or close can invalidate an in-flight snapshot.
    }
  }, [activeKeyRef, activeSessionIdRef, mountedRef, playerPortRef]);

  const select = useCallback(async (candidateId: string | null) => {
    const key = activeKeyRef.current;
    const port = playerPortRef.current;
    if (!key || !port?.selectSubtitleCandidate) return;
    const expectedSessionId = activeSessionIdRef.current;
    setFailedSelection(null);
    try {
      await port.selectSubtitleCandidate({ key, candidateId, expectedSessionId });
    } catch {
      if (mountedRef.current && activeSessionIdRef.current === expectedSessionId &&
          isSamePlaybackKey(activeKeyRef.current, key)) {
        setFailedSelection({ token: keyToken(key), id: candidateId });
      }
    } finally {
      if (mountedRef.current && isSamePlaybackKey(activeKeyRef.current, key)) await refresh();
    }
  }, [activeKeyRef, activeSessionIdRef, mountedRef, playerPortRef, refresh]);

  useEffect(() => {
    if (visible && token) void refresh();
  }, [visible, token, trackId, refresh]);

  return {
    view: view?.token === token ? view.data : null,
    failedSelection: failedSelection?.token === token ? failedSelection : null,
    refresh,
    select,
  };
}
