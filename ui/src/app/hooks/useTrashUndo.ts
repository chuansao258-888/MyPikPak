import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import type { BatchItemResult, TrashUndoResult } from "../../features/files";
import type { TrashPort } from "../../features/trash";
import { newRequestId } from "../../domain/id";
import { zhCN } from "../../locales/zh-CN";

export type TrashRestoreNoticeState =
  | { kind: "missing" | "failed"; key: number }
  | { kind: "unknown"; key: number; results: BatchItemResult[]; receipt: string };

/**
 * BRW-B18a: a completed trash restore. `restoredIds` are the entries that actually came back;
 * consumers re-insert them (same scope) and run one silent revalidation instead of the
 * contentRevision bump that used to wipe the page. `key` is monotonic so a repeat of the same
 * id set still re-fires the effect.
 */
export interface TrashRestoreSignal {
  key: number;
  restoredIds: string[];
}

interface UseTrashUndoOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  trashPort?: TrashPort;
  announceApp: (text: string) => void;
  clearAppToast: () => void;
  holdRef?: MutableRefObject<boolean>;
  onUndoEnded?: () => void;
}

export function useTrashUndo({
  sessionId,
  activeSessionIdRef,
  trashPort,
  announceApp,
  clearAppToast,
  holdRef,
  onUndoEnded,
}: UseTrashUndoOptions) {
  const [trashUndo, setTrashUndo] = useState<{
    sessionId: string; ids: string[]; toast: boolean; key: number;
  } | null>(null);
  const trashUndoRef = useRef(trashUndo);
  trashUndoRef.current = trashUndo;
  const wasToastRef = useRef(false);
  useEffect(() => {
    const isToast = Boolean(trashUndo?.toast);
    if (holdRef) holdRef.current = isToast;
    if (wasToastRef.current && !isToast) {
      onUndoEnded?.();
    }
    wasToastRef.current = isToast;
  }, [trashUndo, holdRef, onUndoEnded]);
  const trashUndoSeq = useRef(0);
  const [trashRestoreNotice, setTrashRestoreNotice] = useState<TrashRestoreNoticeState | null>(null);
  const trashRestoreSeq = useRef(0);
  const trashRestoreSignalSeq = useRef(0);
  const [trashRestore, setTrashRestore] = useState<TrashRestoreSignal | null>(null);

  const publishTrashRestore = useCallback((restoredIds: string[]) => {
    setTrashRestore({ key: ++trashRestoreSignalSeq.current, restoredIds });
  }, []);

  useEffect(() => {
    setTrashUndo(null);
    setTrashRestoreNotice(null);
    // BRW-B18-R9: a session change invalidates the restore signal too; the next session must
    // never re-insert the previous account's rows.
    setTrashRestore(null);
  }, [sessionId]);

  // §2.7: App is the only owner of the undo target; every new T2/session switch/logout clears it.
  const clearTrashUndo = useCallback(() => {
    // Pages can publish a T2 while FilesPage's persistent T3 remains mounted.
    // Consume the ref in the same turn so that stale actions cannot read the old target.
    trashUndoRef.current = null;
    if (holdRef) holdRef.current = false;
    setTrashUndo(null);
  }, [holdRef]);

  const clearTrashState = useCallback(() => {
    trashUndoRef.current = null;
    if (holdRef) holdRef.current = false;
    setTrashUndo(null);
    setTrashRestoreNotice(null);
  }, [holdRef]);

  const clearTrashRestoreNotice = useCallback(() => {
    setTrashRestoreNotice(null);
  }, []);

  const handleTrashSucceeded = useCallback((entryIds: string[], options: { toast: boolean }) => {
    const expected = activeSessionIdRef.current;
    if (!expected || entryIds.length === 0) return;
    setTrashRestoreNotice(null);
    if (holdRef) holdRef.current = options.toast;
    // A trash success is itself a T2. Replace any existing App capsule before
    // exposing the undo capsule so there is never more than one transient owner.
    clearAppToast();
    setTrashUndo({ sessionId: expected, ids: [...entryIds], toast: options.toast, key: ++trashUndoSeq.current });
  }, [activeSessionIdRef, clearAppToast, holdRef]);

  const handleUndoTrash = useCallback(async (): Promise<TrashUndoResult> => {
    const target = trashUndoRef.current;
    const expected = activeSessionIdRef.current;
    const restore = trashPort?.restore;
    if (!target || !restore || !expected || target.sessionId !== expected) return { status: "stale" };
    // Consume synchronously so a second click cannot restore the same subset.
    trashUndoRef.current = null;
    if (holdRef) holdRef.current = false;
    setTrashUndo(null);
    try {
      const result = await restore({
        entryIds: target.ids,
        expectedSessionId: expected,
        requestId: newRequestId(),
      });
      if (activeSessionIdRef.current !== expected) return { status: "stale" };
      if (result.status === "original_parent_missing") {
        setTrashRestoreNotice({ kind: "missing", key: ++trashRestoreSeq.current });
        return { status: "failed" };
      }
      const restoredItems = result.results.filter((item) => item.outcome === "succeeded");
      const restored = restoredItems.length;
      publishTrashRestore(restoredItems.map((item) => item.entryId));
      if (result.results.every((item) => item.outcome === "succeeded")) {
        announceApp(zhCN.files.restoredAnnouncement(restored));
        return { status: "restored", count: restored };
      }
      const receipt = result.results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId;
      if (receipt) {
        // Unknown restore is retained with its mutation receipt: reconcile, never resend.
        setTrashRestoreNotice({ kind: "unknown", key: ++trashRestoreSeq.current, results: result.results, receipt });
        return { status: "failed" };
      }
      setTrashRestoreNotice({ kind: "failed", key: ++trashRestoreSeq.current });
      return { status: "failed" };
    } catch {
      if (activeSessionIdRef.current !== expected) return { status: "stale" };
      setTrashRestoreNotice({ kind: "failed", key: ++trashRestoreSeq.current });
      return { status: "failed" };
    }
  }, [activeSessionIdRef, announceApp, publishTrashRestore, trashPort]);

  const reconcileTrashRestore = useCallback(async () => {
    const notice = trashRestoreNotice;
    const expected = activeSessionIdRef.current;
    if (!notice || notice.kind !== "unknown" || !expected || !trashPort?.reconcileMutation) return;
    try {
      const outcome = await trashPort.reconcileMutation({ mutationReceiptId: notice.receipt, expectedSessionId: expected });
      if (activeSessionIdRef.current !== expected) return;
      const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
      const results = notice.results.map((item) => observed.get(item.entryId) ?? item);
      const receipt = results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId ?? notice.receipt;
      if (results.some((item) => item.outcome === "unknown")) {
        setTrashRestoreNotice({ kind: "unknown", key: ++trashRestoreSeq.current, results, receipt });
        return;
      }
      if (results.some((item) => item.outcome === "failed")) {
        setTrashRestoreNotice({ kind: "failed", key: ++trashRestoreSeq.current });
        return;
      }
      const restoredItems = results.filter((item) => item.outcome === "succeeded");
      const restored = restoredItems.length;
      publishTrashRestore(restoredItems.map((item) => item.entryId));
      announceApp(zhCN.files.restoredAnnouncement(restored));
      setTrashRestoreNotice(null);
    } catch {
      if (activeSessionIdRef.current === expected) {
        setTrashRestoreNotice({ kind: "unknown", key: ++trashRestoreSeq.current, results: notice.results, receipt: notice.receipt });
      }
    }
  }, [activeSessionIdRef, announceApp, publishTrashRestore, trashPort, trashRestoreNotice]);

  return {
    trashUndo,
    trashRestoreNotice,
    trashRestore,
    handleTrashSucceeded,
    handleUndoTrash,
    reconcileTrashRestore,
    clearTrashUndo,
    clearTrashState,
    clearTrashRestoreNotice,
  };
}
