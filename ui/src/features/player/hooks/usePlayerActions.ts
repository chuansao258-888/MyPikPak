import { useCallback, useRef, type Dispatch, type MutableRefObject } from "react";
import type { OpenedPlayback, PlaybackPort, PlaybackSessionKey } from "../../viewer";
import { failureKindFromErrorCode } from "../state/failure";
import type { PlayerStateAction } from "../state/reducer";
import type { PlaybackRate, PlayerPort, PlayerState } from "../state/types";

export interface UsePlayerActionsOptions {
  portRef: MutableRefObject<PlaybackPort>;
  playerPortRef: MutableRefObject<PlayerPort | undefined>;
  mountedRef: MutableRefObject<boolean>;
  activeSessionIdRef: MutableRefObject<string>;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>;
  playerStateRef: MutableRefObject<PlayerState>;
  staleResyncAttemptedRef: MutableRefObject<boolean>;
  dispatch: Dispatch<PlayerStateAction>;
  setOpened: (opened: OpenedPlayback) => void;
  setRecoveredNotice: (value: boolean) => void;
  setQualityFallbackOpen: (value: boolean) => void;
  setSubtitleFailedOpen: (value: boolean) => void;
  onCloseActiveMenu: () => void;
  handleSessionError: (
    err: unknown,
    reqSessionId: string,
    reqKey?: PlaybackSessionKey | null,
  ) => Promise<boolean>;
}

export function usePlayerActions({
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
  onCloseActiveMenu,
  handleSessionError,
}: UsePlayerActionsOptions) {
  const seekInFlightRef = useRef(false);
  const inFlightSeekMsRef = useRef<number | null>(null);
  const pendingSeekMsRef = useRef<number | null>(null);
  const refreshInFlightRef = useRef(false);

  const togglePlayPause = useCallback(async () => {
    const key = activeKeyRef.current;
    if (!key) return;
    const phase = playerStateRef.current.phase;
    if (phase === "loading" || phase === "reconnecting" || phase === "failed") return;
    const action = phase === "playing" ? "pause" : "play";
    try {
      const next = await portRef.current.control({
        playbackId: key.playbackId,
        windowId: key.windowId,
        generation: key.generation,
        action,
        expectedSessionId: activeSessionIdRef.current,
      });
      if (!mountedRef.current) return;
      staleResyncAttemptedRef.current = false;
      if (next.state !== "ready") dispatch({ type: "set_phase", phase: next.state });
    } catch (err) {
      if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current, key);
    }
  }, [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, playerStateRef, portRef, staleResyncAttemptedRef]);

  const seekTo = useCallback(
    async (rawTargetMs: number) => {
      const key = activeKeyRef.current;
      const pPort = playerPortRef.current;
      if (!key || !pPort) return;
      const mediaDurationMs = playerStateRef.current.durationMs;
      const clamped = Math.max(
        0,
        Math.min(
          Math.round(rawTargetMs),
          mediaDurationMs > 0 ? mediaDurationMs : Math.max(0, Math.round(rawTargetMs)),
        ),
      );

      if (seekInFlightRef.current) {
        pendingSeekMsRef.current = clamped;
        dispatch({ type: "set_position", positionMs: clamped });
        return;
      }

      seekInFlightRef.current = true;
      inFlightSeekMsRef.current = clamped;
      dispatch({ type: "set_position", positionMs: clamped });
      try {
        const res = await pPort.seek({
          key,
          positionMs: clamped,
          expectedSessionId: activeSessionIdRef.current,
        });
        if (mountedRef.current) {
          staleResyncAttemptedRef.current = false;
          if (pendingSeekMsRef.current === null) {
            dispatch({ type: "set_position", positionMs: res.positionMs });
          }
        }
      } catch (err) {
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current, key);
      } finally {
        seekInFlightRef.current = false;
        inFlightSeekMsRef.current = null;
        const queued = pendingSeekMsRef.current;
        if (queued !== null) {
          pendingSeekMsRef.current = null;
          void seekTo(queued);
        }
      }
    },
    [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, playerPortRef, playerStateRef, staleResyncAttemptedRef],
  );

  const seekBy = useCallback(
    (deltaMs: number) => {
      const base =
        pendingSeekMsRef.current ??
        inFlightSeekMsRef.current ??
        playerStateRef.current.positionMs;
      return seekTo(base + deltaMs);
    },
    [playerStateRef, seekTo],
  );

  const setRate = useCallback(
    async (rate: PlaybackRate) => {
      const key = activeKeyRef.current;
      const pPort = playerPortRef.current;
      if (!key || !pPort) return;
      try {
        const res = await pPort.setRate({ key, rate, expectedSessionId: activeSessionIdRef.current });
        if (mountedRef.current) {
          staleResyncAttemptedRef.current = false;
          dispatch({ type: "set_rate", rate: res.rate });
        }
      } catch (err) {
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current, key);
      }
    },
    [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, playerPortRef, staleResyncAttemptedRef],
  );

  const setVolume = useCallback(
    async (volume: number, muted: boolean) => {
      const key = activeKeyRef.current;
      const pPort = playerPortRef.current;
      if (!key || !pPort) return;
      const clampedVol = Math.max(0, Math.min(100, Math.round(volume)));
      dispatch({ type: "set_volume", volume: clampedVol, muted });
      try {
        const res = await pPort.setVolume({
          key,
          volume: clampedVol,
          muted,
          expectedSessionId: activeSessionIdRef.current,
        });
        if (mountedRef.current) {
          staleResyncAttemptedRef.current = false;
          dispatch({ type: "set_volume", volume: res.volume, muted: res.muted });
        }
      } catch (err) {
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current, key);
      }
    },
    [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, playerPortRef, staleResyncAttemptedRef],
  );

  const switchVariant = useCallback(
    async (variantId: string) => {
      const key = activeKeyRef.current;
      const pPort = playerPortRef.current;
      if (!key || !pPort) return;
      const target = playerStateRef.current.variants.find((v) => v.id === variantId);
      if (!target || !target.selectable) return;
      try {
        const res = await pPort.switchVariant({
          key,
          variantId,
          expectedSessionId: activeSessionIdRef.current,
        });
        if (!mountedRef.current) return;
        staleResyncAttemptedRef.current = false;
        dispatch({ type: "set_variant", variantId: res.variantId });
        if (res.fellBack) {
          onCloseActiveMenu();
          setQualityFallbackOpen(true);
        }
      } catch (err) {
        if (!mountedRef.current) return;
        const handled = await handleSessionError(err, activeSessionIdRef.current, key);
        if (!handled) {
          onCloseActiveMenu();
          setQualityFallbackOpen(true);
        }
      }
    },
    [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, onCloseActiveMenu, playerPortRef, playerStateRef, setQualityFallbackOpen, staleResyncAttemptedRef],
  );

  const selectTrack = useCallback(
    async (kind: "audio" | "subtitle", trackId: string | null) => {
      const key = activeKeyRef.current;
      const pPort = playerPortRef.current;
      if (!key || !pPort) return;
      try {
        const res = await pPort.selectTrack({
          key,
          kind,
          trackId,
          expectedSessionId: activeSessionIdRef.current,
        });
        if (!mountedRef.current) return;
        staleResyncAttemptedRef.current = false;
        if (kind === "audio") {
          dispatch({ type: "set_audio_track", trackId: res.trackId ?? trackId ?? undefined });
        } else {
          dispatch({ type: "set_subtitle_track", trackId: res.trackId ?? trackId ?? undefined });
        }
      } catch (err) {
        if (!mountedRef.current) return;
        const handled = await handleSessionError(err, activeSessionIdRef.current, key);
        if (!handled && kind === "subtitle") {
          onCloseActiveMenu();
          setSubtitleFailedOpen(true);
        }
      }
    },
    [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, onCloseActiveMenu, playerPortRef, setSubtitleFailedOpen, staleResyncAttemptedRef],
  );

  const pickSubtitle = useCallback(async () => {
    const key = activeKeyRef.current;
    const pPort = playerPortRef.current;
    if (!key || !pPort) return;
    try {
      const picked = await pPort.pickSubtitle({ key, expectedSessionId: activeSessionIdRef.current });
      if (!mountedRef.current || !picked) return;
      staleResyncAttemptedRef.current = false;
      dispatch({
        type: "add_subtitle_track",
        track: { trackId: picked.trackId, kind: "subtitle", label: picked.fileName, embedded: false },
      });
    } catch (err) {
      if (!mountedRef.current) return;
      const handled = await handleSessionError(err, activeSessionIdRef.current, key);
      if (!handled) {
        onCloseActiveMenu();
        setSubtitleFailedOpen(true);
      }
    }
  }, [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, onCloseActiveMenu, playerPortRef, setSubtitleFailedOpen, staleResyncAttemptedRef]);

  const runStreamRestart = useCallback(async (
    run: (key: PlaybackSessionKey, expectedSessionId: string) => Promise<OpenedPlayback & { playerState?: PlayerState }>,
    kindOnFailure: (err: unknown) => "link_expired" | "network_failed",
  ) => {
    const key = activeKeyRef.current;
    if (!key || refreshInFlightRef.current) return;
    refreshInFlightRef.current = true;
    dispatch({ type: "set_phase", phase: "reconnecting" });
    try {
      const refreshed = await run(key, activeSessionIdRef.current);
      if (!mountedRef.current) return;
      staleResyncAttemptedRef.current = false;
      const nextKey: PlaybackSessionKey = {
        playbackId: refreshed.playbackId,
        windowId: refreshed.windowId,
        generation: refreshed.generation,
      };
      activeKeyRef.current = nextKey;
      setOpened(refreshed);
      if (refreshed.playerState) {
        dispatch({ type: "hydrate", state: refreshed.playerState });
      } else {
        dispatch({ type: "set_phase", phase: "playing" });
      }
      setRecoveredNotice(true);
    } catch (err) {
      if (!mountedRef.current) return;
      const handled = await handleSessionError(err, activeSessionIdRef.current, key);
      if (!handled) dispatch({ type: "set_phase", phase: "failed", failureKind: kindOnFailure(err) });
    } finally {
      refreshInFlightRef.current = false;
    }
  }, [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, setOpened, setRecoveredNotice, staleResyncAttemptedRef]);

  const refreshStream = useCallback(async () => {
    const pPort = playerPortRef.current;
    if (!pPort) return;
    await runStreamRestart((key, expectedSessionId) => pPort.refreshStream({ key, expectedSessionId }), () => "link_expired");
  }, [playerPortRef, runStreamRestart]);

  const reconnectStream = useCallback(async () => {
    const pPort = playerPortRef.current;
    if (!pPort) return;
    const run = pPort.reconnectStream ?? pPort.refreshStream;
    await runStreamRestart(
      (key, expectedSessionId) => run.call(pPort, { key, expectedSessionId }),
      (err) => {
        const kind = failureKindFromErrorCode((err as { code?: string } | null)?.code);
        return kind === "link_expired" ? "link_expired" : "network_failed";
      },
    );
  }, [playerPortRef, runStreamRestart]);

  const launchExternal = useCallback(
    async (playerId: string) => {
      const key = activeKeyRef.current;
      const pPort = playerPortRef.current;
      if (!key || !pPort) return;
      try {
        await pPort.launchExternal({ key, playerId, expectedSessionId: activeSessionIdRef.current });
        if (mountedRef.current) staleResyncAttemptedRef.current = false;
      } catch (err) {
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current, key);
      }
    },
    [activeKeyRef, activeSessionIdRef, handleSessionError, mountedRef, playerPortRef, staleResyncAttemptedRef],
  );

  const setFullscreen = useCallback(
    async (fullscreen: boolean) => {
      const key = activeKeyRef.current;
      const pPort = playerPortRef.current;
      if (!key || !pPort?.setFullscreen) return;
      try {
        const res = await pPort.setFullscreen({
          key,
          fullscreen,
          expectedSessionId: activeSessionIdRef.current,
        });
        if (mountedRef.current) {
          staleResyncAttemptedRef.current = false;
          dispatch({ type: "set_fullscreen", fullscreen: res.fullscreen });
        }
      } catch (err) {
        if (mountedRef.current) await handleSessionError(err, activeSessionIdRef.current, key);
      }
    },
    [activeKeyRef, activeSessionIdRef, dispatch, handleSessionError, mountedRef, playerPortRef, staleResyncAttemptedRef],
  );

  return {
    seekInFlightRef,
    pendingSeekMsRef,
    togglePlayPause,
    seekTo,
    seekBy,
    setRate,
    setVolume,
    switchVariant,
    selectTrack,
    pickSubtitle,
    refreshStream,
    reconnectStream,
    launchExternal,
    setFullscreen,
  };
}
