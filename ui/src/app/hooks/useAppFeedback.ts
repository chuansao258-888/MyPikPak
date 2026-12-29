import { useCallback, useEffect, useRef, useState } from "react";
import type { IconName } from "../../components";
import { isReducedMotionActive, resolveDuration } from "../../components/motion";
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
  /** When true (e.g. a trash undo capsule is up or starting), queued successes wait. */
  isHeld?: () => boolean;
}

function selectionBarExitDelay(): number {
  const exitMs = resolveDuration("exit", isReducedMotionActive());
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

interface QueuedToast {
  key: number;
  message: string;
  icon: IconName;
  action?: { label: string; onClick: () => void };
}

interface ActiveQueuedToast extends QueuedToast {
  shownAt: number | null;
}

const SUCCESS_MIN_VISIBLE_MS = 1_000;

export function useAppFeedback({ onBeforePublish, isHeld }: UseAppFeedbackOptions = {}) {
  const [appAnnouncement, setAppAnnouncement] = useState<{ key: number; text: string } | null>(null);
  const [appToast, setAppToast] = useState<AppToastState | null>(null);
  const appToastRef = useRef<AppToastState | null>(null);
  appToastRef.current = appToast;
  const pendingRef = useRef<PendingToast | null>(null);
  const queuedRef = useRef<QueuedToast[]>([]);
  const activeQueuedRef = useRef<ActiveQueuedToast | null>(null);
  const appToastSeq = useRef(0);
  const appAnnounceSeq = useRef(0);
  const onBeforePublishRef = useRef(onBeforePublish);
  onBeforePublishRef.current = onBeforePublish;
  const isHeldRef = useRef(isHeld);
  isHeldRef.current = isHeld;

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
    appToastRef.current = pending.request;
    if (activeQueuedRef.current && activeQueuedRef.current.key === pending.request.key) {
      activeQueuedRef.current.shownAt = Date.now();
    }
    setAppToast(pending.request);
  }, []);

  const schedulePending = useCallback((pending: PendingToast) => {
    if (!getSelectionBarPresence().open) {
      const delay = selectionBarExitDelay();
      if (delay <= 0) {
        mountPending(pending);
        return;
      }
      pending.timer = window.setTimeout(() => mountPending(pending), delay);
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
      pending.timer = window.setTimeout(() => mountPending(pending), delay);
    }, 0);
  }, [mountPending]);

  const showNextQueued = useCallback(() => {
    if (pendingRef.current || appToastRef.current || isHeldRef.current?.()) return;
    const next = queuedRef.current.shift();
    if (!next) return;
    const request: AppToastState = {
      key: next.key,
      message: next.message,
      icon: next.icon,
      action: next.action,
    };
    activeQueuedRef.current = { ...next, shownAt: null };
    const pending: PendingToast = { request, timer: null, probe: null };
    pendingRef.current = pending;
    schedulePending(pending);
  }, [schedulePending]);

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
    // If replacing a queued success seen for less than 1 s, put it back at the front.
    const activeQueued = activeQueuedRef.current;
    if (activeQueued && (pending?.request.key === activeQueued.key || current?.key === activeQueued.key)) {
      const seenMs = activeQueued.shownAt === null ? 0 : Date.now() - activeQueued.shownAt;
      if (seenMs < SUCCESS_MIN_VISIBLE_MS) {
        queuedRef.current.unshift({
          key: activeQueued.key,
          message: activeQueued.message,
          icon: activeQueued.icon,
          action: activeQueued.action,
        });
      }
      activeQueuedRef.current = null;
    }
    cancelPending();
    if (pending?.request.onDone) pending.request.onDone();
    else current?.onDone?.();
    appToastRef.current = null;
    setAppToast(null);
    const request: AppToastState = { key: ++appToastSeq.current, message, icon, action, onDone };
    const next: PendingToast = { request, timer: null, probe: null };
    pendingRef.current = next;
    schedulePending(next);
    return request.key;
  }, [cancelPending, schedulePending]);

  /** Shows a toast when no other toast is up or pending; otherwise queues it FIFO. */
  const publishWhenFree = useCallback((
    message: string,
    icon: IconName = "check",
    action?: { label: string; onClick: () => void },
  ) => {
    const key = ++appToastSeq.current;
    const entry: QueuedToast = { key, message, icon, action };
    if (pendingRef.current || appToastRef.current || isHeldRef.current?.()) {
      queuedRef.current.push(entry);
      return key;
    }
    const request: AppToastState = { key, message, icon, action };
    activeQueuedRef.current = { ...entry, shownAt: null };
    const pending: PendingToast = { request, timer: null, probe: null };
    pendingRef.current = pending;
    schedulePending(pending);
    return key;
  }, [schedulePending]);

  const clearToastQueue = useCallback(() => {
    queuedRef.current = [];
    activeQueuedRef.current = null;
  }, []);

  const clearAppToast = useCallback(() => {
    cancelPending();
    const current = appToastRef.current;
    appToastRef.current = null;
    if (activeQueuedRef.current && current && activeQueuedRef.current.key === current.key) {
      activeQueuedRef.current = null;
    }
    setAppToast(null);
    showNextQueued();
  }, [cancelPending, showNextQueued]);

  const dismissAppToast = useCallback(() => {
    cancelPending();
    const current = appToastRef.current;
    appToastRef.current = null;
    if (activeQueuedRef.current && current && activeQueuedRef.current.key === current.key) {
      activeQueuedRef.current = null;
    }
    setAppToast(null);
    current?.onDone?.();
    showNextQueued();
  }, [cancelPending, showNextQueued]);

  /** Withdraws an unreviewed optimistic toast without running its `onDone`; a newer toast is untouched. */
  const withdrawAppToast = useCallback((key: number) => {
    queuedRef.current = queuedRef.current.filter((entry) => entry.key !== key);
    const pending = pendingRef.current;
    if (pending && pending.request.key === key) {
      cancelPending();
      if (activeQueuedRef.current && activeQueuedRef.current.key === key) {
        activeQueuedRef.current = null;
      }
      showNextQueued();
      return;
    }
    if (appToastRef.current && appToastRef.current.key === key) {
      appToastRef.current = null;
      if (activeQueuedRef.current && activeQueuedRef.current.key === key) {
        activeQueuedRef.current = null;
      }
      setAppToast(null);
      showNextQueued();
    }
  }, [cancelPending, showNextQueued]);

  return {
    appAnnouncement,
    appToast,
    announceApp,
    publishFeedback,
    publishWhenFree,
    resumeToastQueue: showNextQueued,
    clearToastQueue,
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
    let timer: number | undefined;
    if (!getSelectionBarPresence().open) {
      const delay = selectionBarExitDelay();
      if (delay <= 0) {
        setReadyKey(key);
        return undefined;
      }
      timer = window.setTimeout(() => setReadyKey(key), delay);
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
      else pendingTimer = window.setTimeout(() => setReadyKey(key), delay);
    }, 0);
    return () => {
      window.clearTimeout(probe);
      if (pendingTimer !== undefined) window.clearTimeout(pendingTimer);
    };
  }, [key]);
  return key !== null && readyKey === key;
}
