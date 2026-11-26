import { useCallback, useEffect, useRef, useState, type Dispatch, type MutableRefObject } from "react";
import { keyToken, type PlaybackSessionKey } from "../../viewer";
import type { PlayerStateAction } from "../state/reducer";
import type { PlayerPort, ServerSubtitle } from "../state/types";

export type ServerSubtitleStatus = "hidden" | "loading" | "ready" | "error";

export interface ServerSubtitleView {
  status: ServerSubtitleStatus;
  matches: ServerSubtitle[];
  loadingMatchId: string | null;
}

const HIDDEN: ServerSubtitleView = { status: "hidden", matches: [], loadingMatchId: null };

export interface UseServerSubtitlesOptions {
  /** True while the subtitle tab is on screen; the query starts only then. */
  visible: boolean;
  currentKey: PlaybackSessionKey | null;
  playerPortRef: MutableRefObject<PlayerPort | undefined>;
  mountedRef: MutableRefObject<boolean>;
  activeSessionIdRef: MutableRefObject<string>;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>;
  staleResyncAttemptedRef: MutableRefObject<boolean>;
  dispatch: Dispatch<PlayerStateAction>;
  onSelectLoaded: (trackId: string) => void;
  onLoadFailed: () => void;
  handleSessionError: (err: unknown, reqSessionId: string) => Promise<boolean>;
}

interface Cache {
  token: string;
  view: ServerSubtitleView;
  /** Matches already loaded in this session generation, by match id. */
  loaded: Map<string, string>;
}

export function useServerSubtitles(options: UseServerSubtitlesOptions) {
  const { visible, currentKey } = options;
  const optionsRef = useRef(options);
  optionsRef.current = options;
  const cacheRef = useRef<Cache | null>(null);
  const [, setRevision] = useState(0);
  const token = currentKey ? keyToken(currentKey) : null;

  const publish = useCallback((cache: Cache, view: ServerSubtitleView) => {
    cache.view = view;
    if (cacheRef.current === cache && optionsRef.current.mountedRef.current) {
      setRevision((value) => value + 1);
    }
  }, []);

  const query = useCallback(async () => {
    const { activeKeyRef, activeSessionIdRef, playerPortRef, handleSessionError } = optionsRef.current;
    const key = activeKeyRef.current;
    const port = playerPortRef.current;
    if (!key || !port?.listServerSubtitles) return;
    const cache: Cache = { token: keyToken(key), view: HIDDEN, loaded: new Map() };
    cacheRef.current = cache;
    publish(cache, { status: "loading", matches: [], loadingMatchId: null });
    const sessionId = activeSessionIdRef.current;
    try {
      const matches = await port.listServerSubtitles({ key, expectedSessionId: sessionId });
      publish(cache, { status: "ready", matches, loadingMatchId: null });
    } catch (err) {
      if (cacheRef.current !== cache || !optionsRef.current.mountedRef.current) return;
      // A disabled capability hides the section (DESIGN-PREF-27).
      if ((err as { code?: string })?.code === "unsupported_capability") {
        publish(cache, HIDDEN);
        return;
      }
      const handled = await handleSessionError(err, sessionId);
      publish(cache, handled ? HIDDEN : { status: "error", matches: [], loadingMatchId: null });
    }
  }, [publish]);

  useEffect(() => {
    if (visible && token && cacheRef.current?.token !== token) void query();
  }, [visible, token, query]);

  const load = useCallback(
    async (matchId: string) => {
      const current = optionsRef.current;
      const key = current.activeKeyRef.current;
      const port = current.playerPortRef.current;
      const cache = cacheRef.current;
      if (!key || !port?.loadServerSubtitle || !cache || cache.token !== keyToken(key)) return;
      if (cache.view.loadingMatchId !== null) return;
      const loadedTrack = cache.loaded.get(matchId);
      if (loadedTrack) {
        current.onSelectLoaded(loadedTrack);
        return;
      }
      publish(cache, { ...cache.view, loadingMatchId: matchId });
      const sessionId = current.activeSessionIdRef.current;
      try {
        const loaded = await port.loadServerSubtitle({ key, matchId, expectedSessionId: sessionId });
        if (cacheRef.current !== cache || !optionsRef.current.mountedRef.current) return;
        const activeKey = optionsRef.current.activeKeyRef.current;
        if (!activeKey || keyToken(activeKey) !== cache.token) return;
        optionsRef.current.staleResyncAttemptedRef.current = false;
        cache.loaded.set(matchId, loaded.trackId);
        optionsRef.current.dispatch({
          type: "add_subtitle_track",
          track: { trackId: loaded.trackId, kind: "subtitle", label: loaded.fileName, embedded: false },
        });
      } catch (err) {
        if (cacheRef.current !== cache || !optionsRef.current.mountedRef.current) return;
        const handled = await optionsRef.current.handleSessionError(err, sessionId);
        if (!handled) optionsRef.current.onLoadFailed();
      } finally {
        publish(cache, { ...cache.view, loadingMatchId: null });
      }
    },
    [publish],
  );

  const cache = cacheRef.current;
  const view = cache && cache.token === token ? cache.view : HIDDEN;

  return { view, load, retry: query };
}
