import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { zhCN } from "../../../locales/zh-CN";
import {
  keyToken,
  type OpenedPlayback,
  type PlaybackPort,
  type PlaybackSessionKey,
  type ViewerHostAction,
} from "../../viewer";
import { createDefaultPlayerState, playerStateReducer } from "../state/reducer";
import type {
  ExternalPlayer,
  PlayerPort,
  PlayerState,
  SubtitleStyle,
} from "../state/types";
import { usePlayerActions } from "./usePlayerActions";
import { usePlayerSubscriptions } from "./usePlayerSubscriptions";
import { useServerSubtitles } from "./useServerSubtitles";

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
    resumeFromMs: opened.resumeFromMs ?? base.resumeFromMs,
    failureKind:
      opened.state === "failed"
        ? opened.errorCode === "link_expired"
          ? "link_expired"
          : "media_unavailable"
        : undefined,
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
  const [boundary, setBoundary] = useState<"first" | "last" | null>(null);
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
  const stepInFlightRef = useRef(false);
  const staleResyncAttemptedRef = useRef(false);
  const closedKeysRef = useRef<Set<string>>(new Set());
  const isDraggingRef = useRef(false);
  const playerStateRef = useRef(playerState);
  playerStateRef.current = playerState;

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

  const handleSessionError = useCallback(async (err: unknown, reqSessionId: string): Promise<boolean> => {
    const code = (err as { code?: string })?.code;
    if (code === "session_changed") {
      setSessionClosedCode("session_changed");
      onSessionChangedRef.current?.(err, reqSessionId);
      return true;
    }
    if (code === "stale_session") {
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
      const prev = activeKeyRef.current;
      activeKeyRef.current = null;
      if (prev) closeKeyOnce(prev, reqSessionId);
    };
  }, [entryId, sessionId, closeKeyOnce, handleSessionError]);

  const currentKey: PlaybackSessionKey | null = opened
    ? { playbackId: opened.playbackId, windowId: opened.windowId, generation: opened.generation }
    : null;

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
    handleSessionError,
  });

  const serverSubtitles = useServerSubtitles({
    visible: subtitleTabVisible,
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

  const runFilmControl = useCallback(
    async (action: "step_prev" | "step_next" | "select", targetEntryId?: string) => {
      const current = opened;
      const key = activeKeyRef.current;
      if (!current || !key || stepInFlightRef.current) return;
      const { currentIndex, items } = current.film;
      if (action === "step_prev" && currentIndex <= 0) {
        setBoundary("first");
        return;
      }
      if (action === "step_next" && currentIndex >= items.length - 1) {
        setBoundary("last");
        return;
      }
      if (action === "select" && targetEntryId === current.entryId) {
        setBoundary(null);
        return;
      }

      stepInFlightRef.current = true;
      setBoundary(null);
      try {
        const nextOpened = await portRef.current.control({
          playbackId: key.playbackId,
          windowId: key.windowId,
          generation: key.generation,
          action,
          ...(targetEntryId !== undefined ? { entryId: targetEntryId } : {}),
          expectedSessionId: activeSessionIdRef.current,
        });
        if (!mountedRef.current) return;
        staleResyncAttemptedRef.current = false;
        const nextKey: PlaybackSessionKey = {
          playbackId: nextOpened.playbackId,
          windowId: nextOpened.windowId,
          generation: nextOpened.generation,
        };
        activeKeyRef.current = nextKey;
        setOpened(nextOpened);
        const portState = playerPortRef.current?.getInitialState?.(nextKey);
        dispatch({ type: "hydrate", state: portState ?? mapOpenedToPlayerState(nextOpened, playerStateRef.current) });
      } catch (err) {
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current);
      } finally {
        stepInFlightRef.current = false;
      }
    },
    [opened, handleSessionError],
  );

  const stepPrev = useCallback(() => void runFilmControl("step_prev"), [runFilmControl]);
  const stepNext = useCallback(() => void runFilmControl("step_next"), [runFilmControl]);
  const selectEntry = useCallback((id: string) => void runFilmControl("select", id), [runFilmControl]);

  const closeViewer = useCallback(async () => {
    const key = activeKeyRef.current;
    if (key) {
      activeKeyRef.current = null;
      closeKeyOnce(key, activeSessionIdRef.current);
    }
    if (portRef.current.closeWindow) {
      await portRef.current.closeWindow().catch(() => undefined);
    }
    onCloseRef.current?.();
  }, [closeKeyOnce]);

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
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current);
        return { accepted: false, route: "viewer" as const };
      }
    },
    [handleSessionError],
  );

  const dismissResumeNotice = useCallback(() => dispatch({ type: "dismiss_resume" }), []);

  return {
    opened, currentKey, playerState, boundary, setBoundary, keepLongEdge,
    actionNotice, setActionNotice, recoveredNotice, qualityFallbackOpen, setQualityFallbackOpen,
    subtitleFailedOpen, setSubtitleFailedOpen, externalPlayers, sessionClosedCode,
    subtitleStyle, updateSubtitleStyle, isDraggingRef, ...actions,
    stepPrev, stepNext, selectEntry, closeViewer, triggerHostAction, dismissResumeNotice,
    serverSubtitles,
  };
}
