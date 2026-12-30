import { useCallback, useEffect, useRef } from "react";
import type { UploadTarget } from "../state/types";
import type { DropPort, UploadDroppedEvent } from "./useFileDrop";

export type DropHandleResult = "handled" | "busy";

interface ClaimedDrop {
  target: UploadTarget;
  noticeKey?: number;
}

interface QueuedDrop {
  event: UploadDroppedEvent;
  target: UploadTarget;
  noticeKey?: number;
}

interface UseDropQueueOptions {
  sessionId: string | undefined;
  dropPort?: DropPort;
  onStartNotice: () => number | undefined;
  onWithdrawNotice: (key: number | undefined) => void;
  onHandleDrop: (
    event: UploadDroppedEvent,
    target: UploadTarget,
    startNoticeKey?: number,
  ) => Promise<DropHandleResult>;
}

/**
 * LC-134: owns `dropToken -> target` mappings, the session-wide `upload_dropped`
 * subscription, and a FIFO queue of answers waiting for an in-flight start action.
 * Mounted once in `useUploadFlow` so drops survive leaving the files page.
 */
export function useDropQueue({
  sessionId,
  dropPort,
  onStartNotice,
  onWithdrawNotice,
  onHandleDrop,
}: UseDropQueueOptions) {
  const pendingRef = useRef<Map<string, ClaimedDrop>>(new Map());
  const queueRef = useRef<QueuedDrop[]>([]);
  const drainingRef = useRef(false);
  /** The other start ended while a drop was being handed over: a "busy" answer is out of date then. */
  const idleAgainRef = useRef(false);
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  const onStartNoticeRef = useRef(onStartNotice);
  onStartNoticeRef.current = onStartNotice;
  const onWithdrawNoticeRef = useRef(onWithdrawNotice);
  onWithdrawNoticeRef.current = onWithdrawNotice;
  const onHandleDropRef = useRef(onHandleDrop);
  onHandleDropRef.current = onHandleDrop;

  const drainQueue = useCallback(() => {
    if (drainingRef.current) return;
    const next = queueRef.current[0];
    if (!next) return;
    drainingRef.current = true;
    idleAgainRef.current = false;
    const runSession = sessionIdRef.current;
    void onHandleDropRef.current(next.event, next.target, next.noticeKey).then((result) => {
      // Another session has already emptied the queue and may be handing over a drop of its own.
      if (sessionIdRef.current !== runSession) return;
      drainingRef.current = false;
      if (result === "handled") {
        if (queueRef.current[0] === next) queueRef.current.shift();
        drainQueue();
      } else if (idleAgainRef.current) {
        drainQueue();
      }
    });
  }, []);

  const claimDrop = useCallback((dropToken: string, target: UploadTarget) => {
    if (!sessionIdRef.current || !dropToken || pendingRef.current.has(dropToken)) return;
    const noticeKey = onStartNoticeRef.current();
    pendingRef.current.set(dropToken, { target, noticeKey });
  }, []);

  const notifyIdle = useCallback(() => {
    idleAgainRef.current = true;
    drainQueue();
  }, [drainQueue]);

  useEffect(() => {
    const clearAll = () => {
      for (const claimed of pendingRef.current.values()) {
        onWithdrawNoticeRef.current(claimed.noticeKey);
      }
      pendingRef.current.clear();
      for (const queued of queueRef.current) {
        onWithdrawNoticeRef.current(queued.noticeKey);
      }
      queueRef.current = [];
      drainingRef.current = false;
    };
    if (!sessionId || !dropPort) {
      clearAll();
      return undefined;
    }
    const stopDropped = dropPort.subscribeUploadDropped((event) => {
      const claimed = pendingRef.current.get(event.dropToken);
      if (!claimed) return;
      pendingRef.current.delete(event.dropToken);
      if (!event.dropId && !event.error) {
        onWithdrawNoticeRef.current(claimed.noticeKey);
        return;
      }
      queueRef.current.push({
        event,
        target: claimed.target,
        noticeKey: claimed.noticeKey,
      });
      drainQueue();
    });
    return () => {
      stopDropped();
      clearAll();
    };
  }, [sessionId, dropPort, drainQueue]);

  return { claimDrop, notifyIdle };
}
