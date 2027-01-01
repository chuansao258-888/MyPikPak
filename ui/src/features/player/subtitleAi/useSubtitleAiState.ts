import { useCallback, useEffect, useReducer, useRef, useState, type MutableRefObject } from "react";
import { keyToken, type PlaybackSessionKey } from "../../viewer";
import type { SubtitleSessionInput } from "../state/types";
import { EMPTY_STORE, subtitleAiReducer, visibleState, type OptimisticPress } from "./state";
import type { SubtitleAiPort, SubtitleAiState } from "./types";

export interface SubtitleAiSession {
  port: SubtitleAiPort | undefined;
  currentKey: PlaybackSessionKey | null;
  entryId: string | null;
  sessionId: string;
  activeKeyRef: MutableRefObject<PlaybackSessionKey | null>;
  activeSessionIdRef: MutableRefObject<string>;
  mountedRef: MutableRefObject<boolean>;
  /** True when the error ended or moved the session and is dealt with there. */
  handleSessionError: (error: unknown, sessionId: string, key?: PlaybackSessionKey | null) => Promise<boolean>;
}

export interface SubtitleAiConnection {
  state: SubtitleAiState | null;
  connectionLost: boolean;
  reconnect: () => void;
  /** Runs a call for the current session; `onRefused` hears only failures of this session. */
  call: <T>(
    run: (port: SubtitleAiPort, input: SubtitleSessionInput) => Promise<T>,
    onAnswer: (value: T) => void,
    onRefused: () => void,
  ) => void;
  /** UX-01: shows the press at once, sends it, and takes it back when it is refused. */
  press: (
    optimistic: OptimisticPress,
    run: (port: SubtitleAiPort, input: SubtitleSessionInput) => Promise<void>,
    onRefused: () => void,
  ) => void;
}

export function useSubtitleAiState(session: SubtitleAiSession): SubtitleAiConnection {
  const { port, currentKey, entryId, sessionId } = session;
  const latest = useRef(session);
  latest.current = session;
  const [store, dispatch] = useReducer(subtitleAiReducer, EMPTY_STORE);
  const [connectionLost, setConnectionLost] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const lastPress = useRef(0);
  const sending = useRef<Promise<void>>(Promise.resolve());
  const token = currentKey ? keyToken(currentKey) : null;

  useEffect(() => {
    const key = latest.current.activeKeyRef.current;
    if (!port || !token || !entryId || !key) return;
    const expectedSessionId = latest.current.activeSessionIdRef.current;
    let live = true;
    setConnectionLost(false);
    const unsubscribe = port.subscribe(
      { key, expectedSessionId },
      (state) => {
        if (live) dispatch({ type: "message", entryId, state });
      },
      (error) => {
        if (!live) return;
        void latest.current.handleSessionError(error, expectedSessionId, key).then((handled) => {
          if (live && !handled) setConnectionLost(true);
        });
      },
    );
    return () => {
      live = false;
      unsubscribe();
    };
  }, [port, token, entryId, sessionId, attempt]);

  const call = useCallback<SubtitleAiConnection["call"]>((run, onAnswer, onRefused) => {
    const { port: target, activeKeyRef, activeSessionIdRef, mountedRef } = latest.current;
    const key = activeKeyRef.current;
    if (!target || !key) return;
    const expectedSessionId = activeSessionIdRef.current;
    void run(target, { key, expectedSessionId }).then(
      (value) => {
        if (mountedRef.current) onAnswer(value);
      },
      async (error) => {
        if (!mountedRef.current) return;
        const handled = await latest.current.handleSessionError(error, expectedSessionId, key);
        if (!handled && mountedRef.current) onRefused();
      },
    );
  }, []);

  const press = useCallback<SubtitleAiConnection["press"]>((optimistic, run, onRefused) => {
    const id = ++lastPress.current;
    const video = latest.current.entryId;
    dispatch({ type: "press", id, optimistic });
    call(
      (target, input) => {
        // One after the other: 「停止」 must not reach the backend before its 「开始翻译」.
        const sent = sending.current.then(() => run(target, input));
        sending.current = sent.catch(() => dispatch({ type: "refused", id }));
        return sent;
      },
      () => dispatch({ type: "answered", id }),
      () => {
        if (id === lastPress.current && video === latest.current.entryId) onRefused();
      },
    );
  }, [call]);

  const reconnect = useCallback(() => setAttempt((value) => value + 1), []);

  return { state: visibleState(store, entryId), connectionLost, reconnect, call, press };
}
