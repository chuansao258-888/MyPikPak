import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { newRequestId } from "../../domain/id";
import { zhCN } from "../../locales/zh-CN";
import type { DrivePort } from "../../features/files";
import type { DriveEntry } from "../../domain/drive";
import type {
  BatchRenameController,
  BatchRenameFailedTarget,
  BatchRenameOpenRequest,
  BatchRenamePort,
  BatchRenameProgress,
  BatchRenameResultItem,
  BatchRenameRunKind,
  BatchRenameSummary,
  BatchRunItem,
  SiblingNamesEntry,
} from "../../domain/batchRename";

interface UseBatchRenameOptions {
  sessionId: string | null;
  drivePort: {
    renameEntry?: DrivePort["renameEntry"];
    getEntry?: (input: { expectedSessionId: string; entryId: string }) => Promise<DriveEntry>;
  } | null;
  siblingNames?: (input: { expectedSessionId: string; entryIds: string[] }) => Promise<SiblingNamesEntry[]>;
  onContentRevision?: () => void;
}

const t = zhCN.batchRename;

function errorInfo(error: unknown): { code: string | null; retry: string | null } {
  if (error && typeof error === "object") {
    const value = error as { code?: unknown; retry?: unknown };
    return {
      code: typeof value.code === "string" ? value.code : null,
      retry: typeof value.retry === "string" ? value.retry : null,
    };
  }
  return { code: null, retry: null };
}

/**
 * BRN-06/BRN-07: App-level serial executor. It survives dialog close, keeps
 * the newest undo set for one rename batch, and drops everything on a session
 * change. Every attempt uses a fresh request id (BRN-PR-05).
 */
// BRN-06 requires sequential execution (maxActive = 1) so stop() halts cleanly
// after the current item; chain-safe wave ordering still prevents `ep1->ep2, ep2->ep3` collisions.
const RENAME_CONCURRENCY = 1;

/**
 * Orders batch rename items so chains like `ep1 -> ep2, ep2 -> ep3` in the same
 * folder execute tail-first without false same-name collisions, and returns
 * waves of independent items that can safely run with bounded concurrency.
 */
function buildRenameWaves(items: readonly BatchRunItem[], kind: BatchRenameRunKind): BatchRunItem[][] {
  const fromName = (item: BatchRunItem) => (kind === "undo" ? item.newName : item.originalName);
  const toName = (item: BatchRunItem) => (kind === "undo" ? item.originalName : item.newName);
  const remaining = new Map(items.map((item) => [item.entryId, item]));
  const waves: BatchRunItem[][] = [];

  while (remaining.size > 0) {
    const occupied = new Set<string>();
    for (const item of remaining.values()) {
      occupied.add(`${item.parentId ?? ""}\0${fromName(item).toLowerCase()}`);
    }
    const ready: BatchRunItem[] = [];
    for (const item of remaining.values()) {
      const targetKey = `${item.parentId ?? ""}\0${toName(item).toLowerCase()}`;
      const selfKey = `${item.parentId ?? ""}\0${fromName(item).toLowerCase()}`;
      if (targetKey === selfKey || !occupied.has(targetKey)) {
        ready.push(item);
      }
    }
    if (ready.length === 0) {
      // Cycle (e.g. A -> B, B -> A): execute sequentially in original order.
      waves.push(...[...remaining.values()].map((item) => [item]));
      break;
    }
    for (const item of ready) remaining.delete(item.entryId);
    for (let i = 0; i < ready.length; i += RENAME_CONCURRENCY) {
      waves.push(ready.slice(i, i + RENAME_CONCURRENCY));
    }
  }
  return waves;
}

export function useBatchRename({ sessionId, drivePort, siblingNames, onContentRevision }: UseBatchRenameOptions): BatchRenameController {
  const port = useMemo<BatchRenamePort | null>(() => {
    if (!drivePort?.renameEntry || !drivePort.getEntry) return null;
    return {
      rename: (input) => drivePort.renameEntry!(input),
      getEntry: (input) => drivePort.getEntry!({ entryId: input.entryId, expectedSessionId: input.expectedSessionId }),
      siblingNames: siblingNames ?? (async () => {
        throw { code: "storage_failed", messageKey: "search.storage_failed", retry: "manual" };
      }),
    };
  }, [drivePort, siblingNames]);
  const [request, setRequest] = useState<BatchRenameOpenRequest | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [busyNotice, setBusyNotice] = useState(false);
  const [progress, setProgress] = useState<BatchRenameProgress | null>(null);
  const [summary, setSummary] = useState<BatchRenameSummary | null>(null);
  const summaryRef = useRef(summary);
  summaryRef.current = summary;
  const [failedTargets, setFailedTargets] = useState<BatchRenameFailedTarget[] | null>(null);
  const [canUndo, setCanUndo] = useState(false);

  const requestRef = useRef(request);
  requestRef.current = request;
  const portRef = useRef(port);
  portRef.current = port;
  const sessionRef = useRef(sessionId);
  sessionRef.current = sessionId;
  const previousSessionRef = useRef(sessionId);
  const contentRevisionRef = useRef(onContentRevision);
  contentRevisionRef.current = onContentRevision;
  const undoRef = useRef<{ sessionId: string; items: BatchRunItem[] } | null>(null);
  const stopRef = useRef(false);
  const runToken = useRef(0);
  // The token of the run or undo pre-check under way. A session change moves runToken on,
  // so a task of the old session no longer counts as busy.
  const taskRef = useRef<number | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  // BRN-07: any session/account change discards undo and the running batch.
  useEffect(() => {
    if (previousSessionRef.current === sessionId) return;
    previousSessionRef.current = sessionId;
    runToken.current += 1;
    stopRef.current = true;
    undoRef.current = null;
    setCanUndo(false);
    setSummary(null);
    setFailedTargets(null);
    setRequest(null);
    setDialogOpen(false);
    setBusyNotice(false);
    setProgress(null);
  }, [sessionId]);

  const open = useCallback((next: BatchRenameOpenRequest) => {
    if (!portRef.current || !sessionRef.current || next.entries.length === 0) return;
    // BRN-06/BRN-07: one task at a time. Opening never ends the one under way; it shows it.
    const busy = taskRef.current !== null && taskRef.current === runToken.current;
    setBusyNotice(busy);
    if (busy) {
      setDialogOpen(true);
      return;
    }
    setSummary(null);
    setFailedTargets(null);
    setProgress(null);
    setRequest(next);
    setDialogOpen(true);
  }, []);

  const closeDialog = useCallback(() => {
    // BRN-06: closing the dialog never stops the running task.
    setDialogOpen(false);
    setBusyNotice(false);
    setFailedTargets(null);
  }, []);

  const stop = useCallback(() => {
    stopRef.current = true;
    setProgress((current) => (current && current.running ? { ...current, stopped: true } : current));
  }, []);

  const beginTask = useCallback((kind: BatchRenameRunKind, total: number) => {
    const token = ++runToken.current;
    taskRef.current = token;
    stopRef.current = false;
    setSummary(null);
    setFailedTargets(null);
    setProgress({ kind, index: 0, total, currentName: null, running: true, stopped: false });
    return token;
  }, []);

  /** Ends the task under way with its result; the progress dialog closes with it. */
  const endTask = useCallback((progressAtEnd: BatchRenameProgress | null, result: BatchRenameSummary | null) => {
    taskRef.current = null;
    stopRef.current = false;
    setProgress(progressAtEnd);
    setSummary(result);
    setDialogOpen(false);
    setBusyNotice(false);
  }, []);

  const run = useCallback(async (
    items: BatchRunItem[],
    kind: BatchRenameRunKind,
    seedResults: BatchRenameResultItem[],
    carryUndo: BatchRunItem[],
  ) => {
    const activePort = portRef.current;
    const sid = sessionRef.current;
    const owner = requestRef.current;
    if (!activePort || !sid || !owner) {
      endTask(null, null);
      return;
    }
    const total = items.length;
    const token = beginTask(kind, total);
    const results: BatchRenameResultItem[] = [...seedResults];
    const undoItems: BatchRunItem[] = [...carryUndo];

    let stopped = false;
    let completed = 0;
    const waves = buildRenameWaves(items, kind);
    for (const wave of waves) {
      if (stopRef.current || token !== runToken.current) { stopped = stopRef.current; break; }
      setProgress({
        kind,
        index: Math.min(total, completed + 1),
        total,
        currentName: wave[0]?.originalName ?? null,
        running: true,
        stopped: false,
      });
      const waveResults = await Promise.all(wave.map(async (item): Promise<BatchRenameResultItem | null> => {
        try {
          const outcome = await activePort.rename({
            expectedSessionId: sid,
            requestId: newRequestId(),
            entryId: item.entryId,
            newName: kind === "undo" ? item.originalName : item.newName,
          });
          // A late answer after a session change must not touch the old views.
          if (token !== runToken.current) return null;
          if (outcome.status === "renamed") {
            if (kind === "rename") undoItems.push(item);
            if (mounted.current) owner.onRenamed(item.entryId, kind === "undo" ? item.originalName : item.newName, outcome.entry);
            return { ...item, outcome: "succeeded", direction: kind };
          }
          return { ...item, outcome: "failed", direction: kind, error: zhCN.shell.app.batchRename.duplicateExists(outcome.suggestedName) };
        } catch (error) {
          if (token !== runToken.current) return null;
          const { code, retry } = errorInfo(error);
          const unknown = retry === "reconcile" || code === "mutation_unknown";
          return { ...item, outcome: "failed", direction: kind, error: unknown ? t.unknownResult : (code ?? t.unknownResult) };
        }
      }));
      if (token !== runToken.current) return;
      for (const result of waveResults) {
        if (result) results.push(result);
      }
      completed += wave.length;
      setProgress({ kind, index: Math.min(total, completed), total, currentName: null, running: true, stopped: false });
    }
    if (token !== runToken.current) return;
    endTask(
      { kind, index: results.length, total, currentName: null, running: false, stopped: stopped || stopRef.current },
      { id: token, kind, results },
    );
    if (kind === "rename") {
      undoRef.current = undoItems.length > 0 ? { sessionId: sid, items: undoItems } : null;
      setCanUndo(undoItems.length > 0);
    }
    if (mounted.current) {
      owner.onFinished?.();
      contentRevisionRef.current?.();
    }
  }, [beginTask, endTask]);

  const startRename = useCallback((items: BatchRunItem[]) => {
    void run(items, "rename", [], []);
  }, [run]);

  const startUndo = useCallback(() => {
    if (!summary || summaryRef.current?.id !== summary.id) return;
    const undo = undoRef.current;
    const activePort = portRef.current;
    const sid = sessionRef.current;
    if (!undo || !activePort || !sid || undo.sessionId !== sid) return;
    const token = beginTask("undo", undo.items.length);
    void (async () => {
      // BRN-PR-07: pre-check every target; undo cannot be undone.
      undoRef.current = null;
      setCanUndo(false);
      const results: BatchRenameResultItem[] = [];
      const targets: BatchRunItem[] = [];
      let siblings: Map<string, SiblingNamesEntry> | null = null;
      try {
        const rows = await activePort.siblingNames({
          expectedSessionId: sid,
          entryIds: undo.items.map((item) => item.entryId),
        });
        siblings = new Map(rows.map((row) => [row.entryId, row]));
      } catch {
        siblings = null;
      }
      for (const item of undo.items) {
        if (stopRef.current || token !== runToken.current) break;
        let currentName: string;
        try {
          currentName = (await activePort.getEntry({ expectedSessionId: sid, entryId: item.entryId })).name;
        } catch {
          results.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoNameUnreadable });
          continue;
        }
        if (currentName !== item.newName) {
          results.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoNameChanged });
          continue;
        }
        if (!siblings) {
          results.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoDuplicateCheckFailed });
          continue;
        }
        const sibling = siblings.get(item.entryId);
        if (!sibling) {
          results.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoDuplicateCheckFailed });
          continue;
        }
        if (sibling.siblingNames.includes(item.originalName)) {
          results.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoOriginalConflict });
          continue;
        }
        // Undo renames back to the original name; the run item carries both.
        targets.push(item);
      }
      if (!mounted.current || runToken.current !== token || sessionRef.current !== sid) return;
      if (stopRef.current) {
        // Stopped before the first write: no name has changed, so the undo stays on offer.
        undoRef.current = undo;
        setCanUndo(true);
        endTask(null, summary);
        return;
      }
      await run(targets, "undo", results, []);
    })();
  }, [beginTask, endTask, run, summary]);

  const retryFailed = useCallback(() => {
    const current = summary;
    if (!current) return;
    const failed = current.results.filter((result) => result.outcome === "failed");
    if (failed.length === 0) return;
    const skippedBeforeRetry = current.results.filter((result) => result.outcome === "skipped");
    const carry = undoRef.current?.items ?? [];
    setFailedTargets(null);
    const retryItems = failed.map(({ entryId, originalName, newName, parentId }) => ({ entryId, originalName, newName, parentId }));
    if (current.kind === "rename") {
      void run(retryItems, "rename", [], carry);
      return;
    }
    const activePort = portRef.current;
    const sid = sessionRef.current;
    if (!activePort || !sid) return;
    const token = beginTask("undo", retryItems.length);
    void (async () => {
      const eligible: BatchRunItem[] = [];
      const skipped: BatchRenameResultItem[] = [];
      let rows: Map<string, SiblingNamesEntry> | null = null;
      try {
        rows = new Map((await activePort.siblingNames({ expectedSessionId: sid, entryIds: retryItems.map((item) => item.entryId) }))
          .map((row) => [row.entryId, row]));
      } catch { rows = null; }
      for (const item of retryItems) {
        if (stopRef.current || token !== runToken.current) break;
        try {
          const currentName = (await activePort.getEntry({ expectedSessionId: sid, entryId: item.entryId })).name;
          if (currentName !== item.newName) {
            skipped.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoNameChanged });
          } else if (!rows?.has(item.entryId)) {
            skipped.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoDuplicateCheckFailed });
          } else if (rows.get(item.entryId)!.siblingNames.includes(item.originalName)) {
            skipped.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoOriginalConflict });
          } else {
            eligible.push(item);
          }
        } catch {
          skipped.push({ ...item, outcome: "skipped", direction: "undo", error: zhCN.shell.app.batchRename.undoNameUnreadable });
        }
      }
      if (token !== runToken.current) return;
      if (stopRef.current) {
        endTask(null, current);
        return;
      }
      await run(eligible, "undo", [...skippedBeforeRetry, ...skipped], []);
    })();
  }, [beginTask, endTask, summary, run]);

  const showFailed = useCallback(() => {
    const current = summary;
    if (!current) return;
    const failed = current.results
      .filter((result) => result.outcome === "failed" || result.outcome === "skipped")
      .map((result) => ({ ...result, retryable: result.outcome === "failed", error: result.error ?? t.unknownResult }));
    if (failed.length === 0) return;
    setFailedTargets(failed);
    setDialogOpen(true);
  }, [summary]);

  const dismissSummary = useCallback(() => {
    if (!summary || summaryRef.current !== summary) return;
    setSummary(null);
    setFailedTargets(null);
  }, [summary]);

  return {
    port,
    request,
    dialogOpen,
    busyNotice,
    progress,
    summary,
    failedTargets,
    canUndo,
    open,
    closeDialog,
    stop,
    startRename,
    startUndo,
    retryFailed,
    showFailed,
    dismissSummary,
  };
}
