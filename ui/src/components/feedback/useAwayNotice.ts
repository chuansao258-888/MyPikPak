import { useCallback, useEffect, useRef, type MutableRefObject } from "react";
import { useActiveSessionIdRef } from "./ActiveSessionContext";
import { useOptionalFeedback, type FeedbackAction } from "./FeedbackProvider";

export interface AwayNotice {
  message: string;
  replaceKey: string;
  action?: FeedbackAction;
}

export interface AwayNoticeResult {
  /** False once the page is gone. */
  mountedRef: MutableRefObject<boolean>;
  /** False while the page is kept but another page is shown. */
  activeRef: MutableRefObject<boolean>;
  /** Says in the app region what failed for a page that is not in front; silent once another account is signed in. */
  failAway: (sessionId: string, notice: AwayNotice) => void;
}

/** LC-128: the one way of a page to report a failure that arrives after the user left it. */
export function useAwayNotice(active = true): AwayNoticeResult {
  const feedback = useOptionalFeedback();
  const liveSessionRef = useActiveSessionIdRef();
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);
  const activeRef = useRef(active);
  activeRef.current = active;
  const failAway = useCallback((sessionId: string, notice: AwayNotice) => {
    if (liveSessionRef && liveSessionRef.current !== sessionId) return;
    feedback?.publish({ kind: "error", tone: "error", region: "app", ...notice });
  }, [feedback, liveSessionRef]);
  return { mountedRef, activeRef, failAway };
}
