import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { zhCN } from "../../../locales/zh-CN";
import {
  keyToken,
  type OpenedPlayback,
  type PlaybackPort,
  type PlaybackSessionKey,
  type ViewerHostAction,
} from "../../viewer";
import { useSubtitleAi, type SubtitleAiFailure } from "../subtitleAi";
import { failureKindFromErrorCode } from "../state/failure";
import { createDefaultPlayerState, playerStateReducer } from "../state/reducer";
import type {
  ExternalPlayer,
  PlayerPort,
  PlayerState,
  SubtitleStyle,
} from "../state/types";
import { usePlayerActions } from "./usePlayerActions";
import { usePlayerSubscriptions } from "./usePlayerSubscriptions";
import { useFilmControlQueue } from "./useFilmControlQueue";
import { useServerSubtitles } from "./useServerSubtitles";
import { useSubtitleCandidates } from "./useSubtitleCandidates";

export interface UsePlayerSessionOptions {
  port: PlaybackPort;
  playerPort?: PlayerPort;
  entryId: string;
  sessionId: string;
  initialOpened?: OpenedPlayback;
  initialPlayerState?: PlayerState;
  onClose?: () => void;
  onSessionChanged?: (error: unknown, expectedSessionId: string) => void;
  onCloseActiveMenu?: () => void;
  subtitleTabVisible?: boolean;
}

function mapOpenedToPlayerState(opened: OpenedPlayback, prev?: PlayerState): PlayerState {
  const base = prev ?? createDefaultPlayerState();
  const phase = opened.state === "ready" ? "paused" : opened.state;
  return {
    ...base,
    phase,
    volume: opened.volume ?? base.volume,
    muted: opened.muted ?? base.muted,
    resumeFromMs: opened.resumeFromMs ?? base.resumeFromMs,
    failureKind:
      opened.state === "failed" ? failureKindFromErrorCode(opened.errorCode) : undefined,
  };
}

export function usePlayerSession({
  port,
  playerPort,
  entryId,
  sessionId,
  initialOpened,
  initialPlayerState,
  onClose,
  onSessionChanged,
  onCloseActiveMenu,
  subtitleTabVisible = false,
}: UsePlayerSessionOptions) {
  const [opened, setOpened] = useState<OpenedPlayback | null>(initialOpened ?? null);
  const [playerState, dispatch] = useReducer(
    playerStateReducer,
    initialPlayerState ?? (initialOpened ? mapOpenedToPlayerState(initialOpened) : createDefaultPlayerState()),
  );
  const [keepLongEdge, setKeepLongEdge] = useState(false);
  const [actionNotice, setActionNotice] = useState<string | null>(null);
  const [recoveredNotice, setRecoveredNotice] = useState(false);
  const [qualityFallbackOpen, setQualityFallbackOpen] = useState(false);
  const [subtitleFailedOpen, setSubtitleFailedOpen] = useState(false);
  const [externalPlayers, setExternalPlayers] = useState<ExternalPlayer[]>([]);
  const [sessionClosedCode, setSessionClosedCode] = useState<string | null>(null);
  const [subtitleStyle, setSubtitleStyleState] = useState<SubtitleStyle>({
    position: "bottom",
    size: "medium",
    timingOffsetMs: 0,
  });

  const activeSessionIdRef = useRef(sessionId);
  activeSessionIdRef.current = sessionId;
  const activeKeyRef = useRef<PlaybackSessionKey | null>(
    initialOpened
      ? { playbackId: initialOpened.playbackId, windowId: initialOpened.windowId, generation: initialOpened.generation }
      : null,
  );
  const mountedRef = useRef(true);
  const portRef = useRef(port);
  portRef.current = port;
  const playerPortRef = useRef(playerPort);
  playerPortRef.current = playerPort;
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const onCloseActiveMenuRef = useRef(onCloseActiveMenu);
  onCloseActiveMenuRef.current = onCloseActiveMenu;
  const initialOpenedRef = useRef(initialOpened);
  initialOpenedRef.current = initialOpened;
  const initialPlayerStateRef = useRef(initialPlayerState);
  initialPlayerStateRef.current = initialPlayerState;
  const openSeqRef = useRef(0);
  const staleResyncAttemptedRef = useRef(false);
  const closedKeysRef = useRef<Set<string>>(new Set());
  const fittedMediaKeyRef = useRef<string | null>(null);
  const isDraggingRef = useRef(false);
  const playerStateRef = useRef(playerState);
  playerStateRef.current = playerState;
  const openedRef = useRef<OpenedPlayback | null>(opened);
  openedRef.current = opened;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const closeActiveMenuStable = useCallback(() => {
    onCloseActiveMenuRef.current?.();
  }, []);

  const closeKeyOnce = useCallback((key: PlaybackSessionKey, reqSessionId: string) => {
    const token = keyToken(key);
    if (closedKeysRef.current.has(token)) return;
    closedKeysRef.current.add(token);
    void portRef.current
      .close({ playbackId: key.playbackId, windowId: key.windowId, generation: key.generation, expectedSessionId: reqSessionId })
      .catch(() => undefined);
  }, []);

  const handleSessionError = useCallback(async (
    err: unknown,
    reqSessionId: string,
    reqKey?: PlaybackSessionKey | null,
  ): Promise<boolean> => {
    const code = (err as { code?: string })?.code;
    if (code === "session_changed") {
      setSessionClosedCode("session_changed");
      onSessionChangedRef.current?.(err, reqSessionId);
      return true;
    }
    if (code === "stale_session") {
      // FB-12: a stale error from a superseded generation/request is dropped
      // silently instead of resyncing or closing the newer playback.
      const activeKey = activeKeyRef.current;
      if (
        reqKey &&
        activeKey &&
        (activeKey.playbackId !== reqKey.playbackId ||
          activeKey.windowId !== reqKey.windowId ||
          activeKey.generation > reqKey.generation)
      ) {
        return true;
      }
      if (activeSessionIdRef.current !== reqSessionId) return true;
      const bootstrapFn = portRef.current.bootstrap;
      if (staleResyncAttemptedRef.current || !bootstrapFn) {
        setSessionClosedCode("stale_session");
        onSessionChangedRef.current?.({ code: "stale_session" }, reqSessionId);
        return true;
      }
      staleResyncAttemptedRef.current = true;
      try {
        const res = await bootstrapFn();
        if (!mountedRef.current) return true;
        const nextKey: PlaybackSessionKey = {
          playbackId: res.opened.playbackId,
          windowId: res.opened.windowId,
          generation: res.opened.generation,
        };
        activeSessionIdRef.current = res.expectedSessionId;
        activeKeyRef.current = nextKey;
        setOpened(res.opened);
        const nextState = playerPortRef.current?.getInitialState?.(nextKey);
        if (nextState) dispatch({ type: "hydrate", state: nextState });
        setActionNotice(zhCN.viewer.sessionResyncNotice);
        return true;
      } catch (resyncErr) {
        if (!mountedRef.current) return true;
        const rCode = (resyncErr as { code?: string })?.code ?? "stale_session";
        setSessionClosedCode(rCode);
        onSessionChangedRef.current?.(resyncErr, reqSessionId);
        return true;
      }
    }
    return false;
  }, []);

  const { pendingNav, requestFilmControl, resetControlQueue } = useFilmControlQueue({
    portRef,
    playerPortRef,
    mountedRef,
    activeSessionIdRef,
    activeKeyRef,
    openedRef,
    playerStateRef,
    staleResyncAttemptedRef,
    mapOpened: mapOpenedToPlayerState,
    dispatch,
    setOpened,
    handleSessionError,
    phase: playerState.phase,
  });

  useEffect(() => {
    const reqSessionId = sessionId;
    const seq = ++openSeqRef.current;
    staleResyncAttemptedRef.current = false;

    const hydrateKey = (nextOpened: OpenedPlayback) => {
      const nextKey: PlaybackSessionKey = {
        playbackId: nextOpened.playbackId,
        windowId: nextOpened.windowId,
        generation: nextOpened.generation,
      };
      activeKeyRef.current = nextKey;
      openedRef.current = nextOpened;
      setOpened(nextOpened);
      const portState = playerPortRef.current?.getInitialState?.(nextKey);
      if (portState) {
        dispatch({ type: "hydrate", state: portState });
      } else if (!initialPlayerStateRef.current) {
        dispatch({ type: "hydrate", state: mapOpenedToPlayerState(nextOpened) });
      }
    };

    const preopened = initialOpenedRef.current;
    if (preopened && preopened.entryId === entryId) {
      hydrateKey(preopened);
    } else if (portRef.current.open) {
      void portRef.current
        .open({ entryId, expectedSessionId: reqSessionId })
        .then((nextOpened) => {
          const nextKey: PlaybackSessionKey = {
            playbackId: nextOpened.playbackId,
            windowId: nextOpened.windowId,
            generation: nextOpened.generation,
          };
          if (!mountedRef.current || activeSessionIdRef.current !== reqSessionId || openSeqRef.current !== seq) {
            closeKeyOnce(nextKey, reqSessionId);
            return;
          }
          hydrateKey(nextOpened);
        })
        .catch((err) => {
          if (!mountedRef.current || openSeqRef.current !== seq) return;
          void handleSessionError(err, reqSessionId).then((handled) => {
            if (!handled) dispatch({ type: "set_phase", phase: "failed", failureKind: "media_unavailable" });
          });
        });
    } else if (portRef.current.bootstrap) {
      void portRef.current
        .bootstrap()
        .then((res) => {
          if (!mountedRef.current || openSeqRef.current !== seq) return;
          activeSessionIdRef.current = res.expectedSessionId;
          hydrateKey(res.opened);
        })
        .catch((err) => {
          if (!mountedRef.current || openSeqRef.current !== seq) return;
          setSessionClosedCode((err as { code?: string })?.code ?? "ipc_failed");
        });
    }

    return () => {
      openSeqRef.current += 1;
      resetControlQueue();
      const prev = activeKeyRef.current;
      activeKeyRef.current = null;
      if (prev) closeKeyOnce(prev, reqSessionId);
    };
  }, [entryId, sessionId, closeKeyOnce, handleSessionError, resetControlQueue]);

  const currentKey: PlaybackSessionKey | null = opened
    ? { playbackId: opened.playbackId, windowId: opened.windowId, generation: opened.generation }
    : null;
  const currentFilmItem = opened?.film.items[opened.film.currentIndex];
  const videoWidth = currentFilmItem?.category !== "audio" && typeof currentFilmItem?.width === "number" && currentFilmItem.width > 0
    ? currentFilmItem.width
    : null;
  const videoHeight = currentFilmItem?.category !== "audio" && typeof currentFilmItem?.height === "number" && currentFilmItem.height > 0
    ? currentFilmItem.height
    : null;
  const mediaFitToken = currentKey && currentFilmItem && videoWidth && videoHeight
    ? `${keyToken(currentKey)}:${currentFilmItem.entryId}:${videoWidth}x${videoHeight}`
    : null;

  useEffect(() => {
    if (!keepLongEdge) {
      fittedMediaKeyRef.current = null;
      return;
    }
    if (!currentKey || !mediaFitToken || !videoWidth || !videoHeight) return;
    if (fittedMediaKeyRef.current === mediaFitToken) return;
    fittedMediaKeyRef.current = mediaFitToken;
    void portRef.current
      .fitWindow?.({
        key: currentKey,
        width: videoWidth,
        height: videoHeight,
        expectedSessionId: activeSessionIdRef.current,
      })
      .catch(() => undefined);
  }, [
    keepLongEdge,
    mediaFitToken,
    videoWidth,
    videoHeight,
    currentKey?.playbackId,
    currentKey?.windowId,
    currentKey?.generation,
  ]);

  const actions = usePlayerActions({
    portRef,
    playerPortRef,
    mountedRef,
    activeSessionIdRef,
    activeKeyRef,
    playerStateRef,
    staleResyncAttemptedRef,
    dispatch,
    setOpened,
    setRecoveredNotice,
    setQualityFallbackOpen,
    setSubtitleFailedOpen,
    onCloseActiveMenu: closeActiveMenuStable,
    handleSessionError,
  });

  const subtitleCandidates = useSubtitleCandidates(
    currentKey, playerPortRef, activeKeyRef, activeSessionIdRef, mountedRef,
    Boolean(subtitleTabVisible), playerState.subtitleTrackId,
  );
  usePlayerSubscriptions({
    currentKey,
    portRef,
    playerPortRef,
    mountedRef,
    activeSessionIdRef,
    activeKeyRef,
    isDraggingRef,
    seekInFlightRef: actions.seekInFlightRef,
    pendingSeekMsRef: actions.pendingSeekMsRef,
    dispatch,
    setOpened,
    setKeepLongEdge,
    setQualityFallbackOpen,
    setSubtitleFailedOpen,
    setExternalPlayers,
    onCloseActiveMenu: closeActiveMenuStable,
    onSubtitleCandidatesChanged: subtitleCandidates.refresh,
    handleSessionError,
  });

  const showSubtitleAiFailure = useCallback((failure: SubtitleAiFailure | null) => {
    const texts = zhCN.player.subtitleAi.failures;
    setActionNotice((current) => failure ? texts[failure]
      : Object.values<string | null>(texts).includes(current) ? null : current);
  }, []);
  const subtitleAi = useSubtitleAi({
    port: playerPort?.subtitleAi,
    currentKey,
    entryId: currentFilmItem?.entryId ?? opened?.entryId ?? null,
    sessionId,
    activeKeyRef,
    activeSessionIdRef,
    mountedRef,
    handleSessionError,
    tabVisible: subtitleTabVisible,
    onDialogOpen: closeActiveMenuStable,
    onHiddenFailure: showSubtitleAiFailure,
  });

  const serverSubtitles = useServerSubtitles({
    visible: subtitleTabVisible && !playerPort?.subtitleCandidates,
    currentKey,
    playerPortRef,
    mountedRef,
    activeSessionIdRef,
    activeKeyRef,
    staleResyncAttemptedRef,
    dispatch,
    onSelectLoaded: (trackId) => void actions.selectTrack("subtitle", trackId),
    onLoadFailed: () => {
      closeActiveMenuStable();
      setSubtitleFailedOpen(true);
    },
    handleSessionError,
  });

  const updateSubtitleStyle = useCallback(async (next: SubtitleStyle) => {
    setSubtitleStyleState(next);
    const key = activeKeyRef.current;
    const pPort = playerPortRef.current;
    if (!key || !pPort?.setSubtitleStyle) return;
    await pPort.setSubtitleStyle({ key, style: next, expectedSessionId: activeSessionIdRef.current }).catch(() => undefined);
  }, []);

  const stepPrev = useCallback(() => requestFilmControl("step_prev"), [requestFilmControl]);
  const stepNext = useCallback(() => requestFilmControl("step_next"), [requestFilmControl]);
  const selectEntry = useCallback((id: string) => requestFilmControl("select", id), [requestFilmControl]);

  const closeViewer = useCallback(async () => {
    resetControlQueue();
    const key = activeKeyRef.current;
    if (key) {
      activeKeyRef.current = null;
      closeKeyOnce(key, activeSessionIdRef.current);
    }
    if (portRef.current.closeWindow) {
      await portRef.current.closeWindow().catch(() => undefined);
    }
    onCloseRef.current?.();
  }, [closeKeyOnce, resetControlQueue]);

  const triggerHostAction = useCallback(
    async (action: ViewerHostAction) => {
      const key = activeKeyRef.current;
      if (!key) return { accepted: false, route: "viewer" as const };
      try {
        const res = await portRef.current.requestHostAction({
          playbackId: key.playbackId,
          windowId: key.windowId,
          generation: key.generation,
          action,
          expectedSessionId: activeSessionIdRef.current,
        });
        if (mountedRef.current) staleResyncAttemptedRef.current = false;
        return res;
      } catch (err) {
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current, key);
        return { accepted: false, route: "viewer" as const };
      }
    },
    [handleSessionError],
  );

  const dismissResumeNotice = useCallback(() => dispatch({ type: "dismiss_resume" }), []);

  return {
    opened, currentKey, playerState, pendingNav, keepLongEdge,
    actionNotice, setActionNotice, recoveredNotice, qualityFallbackOpen, setQualityFallbackOpen,
    subtitleFailedOpen, setSubtitleFailedOpen, externalPlayers, sessionClosedCode,
    subtitleStyle, updateSubtitleStyle, isDraggingRef, ...actions,
    stepPrev, stepNext, selectEntry, closeViewer, triggerHostAction, dismissResumeNotice,
    serverSubtitles, subtitleCandidates, subtitleAi,
  };
}
