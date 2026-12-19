import { useEffect, type Dispatch, type MutableRefObject } from "react";
import { isSamePlaybackKey, type OpenedPlayback, type PlaybackEventDto, type PlaybackPort, type PlaybackSessionKey } from "../../viewer";
import { failureKindFromErrorCode } from "../state/failure";
import type { PlayerStateAction } from "../state/reducer";
import type { ExternalPlayer, PlayerEvent, PlayerPort } from "../state/types";

export interface UsePlayerSubscriptionsOptions {
  currentKey: PlaybackSessionKey | null;
  portRef: MutableRefObject<PlaybackPort>;
  playerPortRef: MutableRefObject<PlayerPort | undefined>;
  mountedRef: MutableRefObject<boolean>;
  activeSessionIdRef: MutableRefObject<string>;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>;
  isDraggingRef: MutableRefObject<boolean>;
  seekInFlightRef: MutableRefObject<boolean>;
  pendingSeekMsRef: MutableRefObject<number | null>;
  dispatch: Dispatch<PlayerStateAction>;
  setOpened: (updater: (prev: OpenedPlayback | null) => OpenedPlayback | null) => void;
  setKeepLongEdge: (value: boolean) => void;
  setQualityFallbackOpen: (value: boolean) => void;
  setSubtitleFailedOpen: (value: boolean) => void;
  setExternalPlayers: (list: ExternalPlayer[]) => void;
  onCloseActiveMenu: () => void;
  onSubtitleCandidatesChanged: () => void;
  handleSessionError: (
    err: unknown,
    reqSessionId: string,
    reqKey?: PlaybackSessionKey | null,
  ) => Promise<boolean>;
}

export function usePlayerSubscriptions({
  currentKey,
  portRef,
  playerPortRef,
  mountedRef,
  activeSessionIdRef,
  activeKeyRef,
  isDraggingRef,
  seekInFlightRef,
  pendingSeekMsRef,
  dispatch,
  setOpened,
  setKeepLongEdge,
  setQualityFallbackOpen,
  setSubtitleFailedOpen,
  setExternalPlayers,
  onCloseActiveMenu,
  onSubtitleCandidatesChanged,
  handleSessionError,
}: UsePlayerSubscriptionsOptions) {
  useEffect(() => {
    if (!currentKey) return;
    const subscribedKey: PlaybackSessionKey = {
      playbackId: currentKey.playbackId,
      windowId: currentKey.windowId,
      generation: currentKey.generation,
    };
    const isSupersededStaleError = (err: unknown) => {
      if ((err as { code?: string })?.code !== "stale_session") return false;
      const active = activeKeyRef.current;
      return Boolean(
        active &&
        active.playbackId === subscribedKey.playbackId &&
        active.windowId === subscribedKey.windowId &&
        active.generation > subscribedKey.generation,
      );
    };
    const hasPlayerEvents = Boolean(playerPortRef.current?.subscribePlayerEvents);
    const unsubPlayback = portRef.current.subscribeEvents(
      subscribedKey,
      (event: PlaybackEventDto) => {
        if (!isSamePlaybackKey(activeKeyRef.current, { playbackId: event.playbackId, windowId: event.windowId, generation: event.generation }) &&
            event.generation < (activeKeyRef.current?.generation ?? 0)) {
          return;
        }
        if (event.generation > (activeKeyRef.current?.generation ?? 0)) {
          activeKeyRef.current = { playbackId: event.playbackId, windowId: event.windowId, generation: event.generation };
          setOpened((prev) => (prev ? { ...prev, generation: event.generation } : prev));
        }
        if (event.kind === "subtitleAutoSelected" || event.kind === "subtitleCandidatesChanged") {
          if (isSamePlaybackKey(activeKeyRef.current, event)) onSubtitleCandidatesChanged();
        } else if (event.kind === "keepLongEdge" && typeof event.keep === "boolean") {
          setKeepLongEdge(event.keep);
        } else if (event.kind === "filmChanged" && event.film) {
          const nextFilm = event.film;
          setOpened((prev) => (prev ? { ...prev, film: nextFilm } : prev));
        } else if (!hasPlayerEvents) {
          if (event.kind === "failed" || event.state === "failed") {
            dispatch({
              type: "set_phase",
              phase: "failed",
              failureKind: failureKindFromErrorCode(event.errorCode),
            });
          } else if (event.kind === "ended") {
            dispatch({ type: "set_phase", phase: "ended" });
          } else if (event.state && event.state !== "ready") {
            dispatch({ type: "set_phase", phase: event.state });
          }
        }
      },
      (err) => {
        if (!mountedRef.current || isSupersededStaleError(err)) return;
        void handleSessionError(err, activeSessionIdRef.current, subscribedKey);
      },
    );

    const unsubPlayer = playerPortRef.current?.subscribePlayerEvents?.(
      subscribedKey,
      (event: PlayerEvent) => {
        const active = activeKeyRef.current;
        if (!active || event.playbackId !== active.playbackId || event.windowId !== active.windowId || event.generation < active.generation) {
          return;
        }
        if (event.generation > active.generation) {
          activeKeyRef.current = { playbackId: event.playbackId, windowId: event.windowId, generation: event.generation };
          setOpened((prev) => (prev ? { ...prev, generation: event.generation } : prev));
        }
        if (event.kind === "tick" && (isDraggingRef.current || seekInFlightRef.current || pendingSeekMsRef.current !== null)) {
          return;
        }
        if (event.kind === "failed" && event.failureKind === "quality_fallback") {
          onCloseActiveMenu();
          setQualityFallbackOpen(true);
          return;
        }
        if (event.kind === "failed" && event.failureKind === "subtitle_unavailable") {
          onCloseActiveMenu();
          setSubtitleFailedOpen(true);
          return;
        }
        dispatch({ type: "apply_event", event });
      },
      (err) => {
        if (!mountedRef.current || isSupersededStaleError(err)) return;
        void handleSessionError(err, activeSessionIdRef.current, subscribedKey);
      },
    );

    return () => {
      unsubPlayback();
      unsubPlayer?.();
    };
  }, [
    currentKey?.playbackId,
    currentKey?.windowId,
    activeKeyRef,
    activeSessionIdRef,
    dispatch,
    handleSessionError,
    isDraggingRef,
    mountedRef,
    onCloseActiveMenu,
    onSubtitleCandidatesChanged,
    pendingSeekMsRef,
    playerPortRef,
    portRef,
    seekInFlightRef,
    setKeepLongEdge,
    setOpened,
    setQualityFallbackOpen,
    setSubtitleFailedOpen,
  ]);

  useEffect(() => {
    if (!currentKey || !playerPortRef.current) {
      setExternalPlayers([]);
      return;
    }
    let cancelled = false;
    void playerPortRef.current
      .listExternalPlayers({ key: currentKey, expectedSessionId: activeSessionIdRef.current })
      .then((list) => {
        if (!cancelled && mountedRef.current) setExternalPlayers(list);
      })
      .catch(() => {
        if (!cancelled && mountedRef.current) setExternalPlayers([]);
      });
    return () => {
      cancelled = true;
    };
  }, [currentKey?.playbackId, currentKey?.windowId, activeSessionIdRef, mountedRef, playerPortRef, setExternalPlayers]);
}
