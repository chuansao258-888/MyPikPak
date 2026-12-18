import { useCallback, useEffect, useRef, useState } from "react";
import type { IconName } from "../../components";
import { DURATION, isReducedMotionActive } from "../../components/motion";
import { clearSelectionBarClosedAt, getSnapshot as getSelectionBarPresence } from "../../components/selectionBarPresence";

export interface AppToastState {
  /** Bumped when the same toast is published again: restarts its countdown without remounting. */
  renewal?: number;
  key: number;
  message: string;
  icon: IconName;
  action?: { label: string; onClick: () => void };
  onDone?: () => void;
}

interface UseAppFeedbackOptions {
  onBeforePublish?: () => void;
}

function selectionBarExitDelay(): number {
  const exitMs = isReducedMotionActive() ? 0 : DURATION.exit;
  if (exitMs <= 0) return 0;
  const presence = getSelectionBarPresence();
  if (presence.open) return -1;
  if (presence.closedAt > 0) {
    return Math.max(0, exitMs - (Date.now() - presence.closedAt));
  }
  return 0;
}

interface PendingToast {
  request: AppToastState;
  timer: number | null;
  probe: number | null;
}

export function useAppFeedback({ onBeforePublish }: UseAppFeedbackOptions = {}) {
  const [appAnnouncement, setAppAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const [appToast, setAppToast] = useState<AppToastState | null>(null);
  const appToastRef = useRef<AppToastState | null>(null);
  appToastRef.current = appToast;
  const pendingRef = useRef<PendingToast | null>(null);
  const appToastSeq = useRef(0);
  const appAnnounceSeq = useRef(0);
  const onBeforePublishRef = useRef(onBeforePublish);
  onBeforePublishRef.current = onBeforePublish;

  const cancelPending = useCallback(() => {
    const pending = pendingRef.current;
    if (!pending) return;
    if (pending.timer !== null) window.clearTimeout(pending.timer);
    if (pending.probe !== null) window.clearTimeout(pending.probe);
    pendingRef.current = null;
  }, []);

  const mountPending = useCallback((pending: PendingToast) => {
    if (pendingRef.current !== pending) return;
    if (pending.timer !== null) window.clearTimeout(pending.timer);
    if (pending.probe !== null) window.clearTimeout(pending.probe);
    pendingRef.current = null;
    setAppToast(pending.request);
  }, []);

  const schedulePending = useCallback((pending: PendingToast) => {
    if (isReducedMotionActive()) {
      mountPending(pending);
      return;
    }
    const exitMs = DURATION.exit;
    if (!getSelectionBarPresence().open) {
      const delay = selectionBarExitDelay();
      if (delay <= 0) {
        mountPending(pending);
        return;
      }
      pending.timer = window.setTimeout(() => mountPending(pending), Math.min(delay, exitMs));
      return;
    }
    // Probe on the next tick: a selection-clearing action closes the bar in the same frame,
    // while a selection-keeping action leaves it open (toast then sits 108 px above it).
    pending.probe = window.setTimeout(() => {
      if (pendingRef.current !== pending) return;
      pending.probe = null;
      if (getSelectionBarPresence().open) {
        mountPending(pending);
        return;
      }
      const delay = selectionBarExitDelay();
      if (delay <= 0) {
        mountPending(pending);
        return;
      }
      pending.timer = window.setTimeout(() => mountPending(pending), Math.min(delay, exitMs));
    }, 0);
  }, [mountPending]);

  useEffect(() => {
    clearSelectionBarClosedAt();
    return cancelPending;
  }, [cancelPending]);

  const announceApp = useCallback((text: string) => {
    setAppAnnouncement({ key: ++appAnnounceSeq.current, text });
  }, []);

  const publishFeedback = useCallback((
    message: string,
    icon: IconName = "check",
    action?: { label: string; onClick: () => void },
    onDone?: () => void,
  ) => {
    onBeforePublishRef.current?.();
    const pending = pendingRef.current;
    if (pending && pending.request.message === message && pending.request.icon === icon) {
      pending.request = { ...pending.request, action, onDone };
      return pending.request.key;
    }
    const current = appToastRef.current;
    if (!pending && current && current.message === message && current.icon === icon) {
      // The same toast already on screen stays mounted (no re-entrance flash); only its action refreshes.
      setAppToast((displayed) => displayed && displayed.message === message && displayed.icon === icon
        ? { ...displayed, action, onDone, renewal: (displayed.renewal ?? 0) + 1 }
        : displayed);
      return current.key;
    }
    cancelPending();
    if (pending?.request.onDone) pending.request.onDone();
    else current?.onDone?.();
    setAppToast(null);
    const request: AppToastState = { key: ++appToastSeq.current, message, icon, action, onDone };
    const next: PendingToast = { request, timer: null, probe: null };
    pendingRef.current = next;
    schedulePending(next);
    return request.key;
  }, [cancelPending, schedulePending]);

  const clearAppToast = useCallback(() => {
    cancelPending();
    setAppToast(null);
  }, [cancelPending]);

  const dismissAppToast = useCallback(() => {
    cancelPending();
    appToastRef.current?.onDone?.();
    setAppToast(null);
  }, [cancelPending]);

  /** Withdraws an unreviewed optimistic toast without running its `onDone`; a newer toast is untouched. */
  const withdrawAppToast = useCallback((key: number) => {
    const pending = pendingRef.current;
    if (pending && pending.request.key === key) {
      cancelPending();
      return;
    }
    setAppToast((displayed) => (displayed && displayed.key === key ? null : displayed));
  }, [cancelPending]);

  return {
    appAnnouncement,
    appToast,
    announceApp,
    publishFeedback,
    clearAppToast,
    dismissAppToast,
    withdrawAppToast,
  };
}

/**
 * FB-06 (user 2026-12-19): gates a direct App-level toast (e.g. trash undo) behind the
 * selection-bar exit window so it never overlaps the closing bar.
 */
// reuse-ignore: exit-window delay gate over selection-bar presence; Toast is the visual capsule and 4 s countdown, not this timing responsibility.
export function useSelectionBarExitGate(key: number | string | null): boolean {
  const [readyKey, setReadyKey] = useState<number | string | null>(null);
  useEffect(() => {
    if (key === null) {
      setReadyKey(null);
      return undefined;
    }
    if (isReducedMotionActive()) {
      setReadyKey(key);
      return undefined;
    }
    const exitMs = DURATION.exit;
    let timer: number | undefined;
    if (!getSelectionBarPresence().open) {
      const delay = selectionBarExitDelay();
      if (delay <= 0) {
        setReadyKey(key);
        return undefined;
      }
      timer = window.setTimeout(() => setReadyKey(key), Math.min(delay, exitMs));
      return () => { if (timer !== undefined) window.clearTimeout(timer); };
    }
    let pendingTimer: number | undefined;
    const probe = window.setTimeout(() => {
      if (getSelectionBarPresence().open) {
        setReadyKey(key);
        return;
      }
      const delay = selectionBarExitDelay();
      if (delay <= 0) setReadyKey(key);
      else pendingTimer = window.setTimeout(() => setReadyKey(key), Math.min(delay, exitMs));
    }, 0);
    return () => {
      window.clearTimeout(probe);
      if (pendingTimer !== undefined) window.clearTimeout(pendingTimer);
    };
  }, [key]);
  return key !== null && readyKey === key;
}
