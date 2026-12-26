import { useCallback, useEffect, useRef, useState } from "react";
import type {
  LibraryPort,
  OrganizeIssue,
  OrganizePlan,
  OrganizeProgress,
  OrganizeRun,
  OrganizeStatus,
  OrganizeUndoResult,
} from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import {
  organizeCode,
  organizeEndedIncomplete,
  organizeProgressFromStatus,
  organizeRefusalText,
  organizeRunActive,
  organizeRunView,
} from "./reasons";

const text = zhCN.library.organize;
const STATUS_READ_SPACING_MS = 800;

export type OrganizeResult =
  | { kind: "done"; runId: string; moved: number; failed: number; skipped: number; issues: OrganizeIssue[]; issuesTotal: number }
  | { kind: "undone"; runId: string; done: number; failed: number; undo: OrganizeUndoResult | null };

function sameProgress(prev: OrganizeProgress | null, next: OrganizeProgress): boolean {
  return prev !== null
    && prev.runId === next.runId
    && prev.status === next.status
    && prev.total === next.total
    && prev.done === next.done
    && prev.moved === next.moved
    && prev.skipped === next.skipped
    && prev.failed === next.failed
    && (prev.errorCode ?? null) === (next.errorCode ?? null);
}

function sameRun(prev: OrganizeRun | null, next: OrganizeRun | null): boolean {
  if (prev === next) return true;
  if (!prev || !next) return false;
  return prev.runId === next.runId
    && prev.planId === next.planId
    && prev.status === next.status
    && prev.destinationId === next.destinationId
    && prev.allTogether === next.allTogether
    && (prev.finishedAt ?? null) === (next.finishedAt ?? null)
    && (prev.errorCode ?? null) === (next.errorCode ?? null)
    && (prev.resumeAt ?? null) === (next.resumeAt ?? null);
}

/** LIB-B59 defense: an inactive undo (`canUndo: true`) never reads as waiting. */
function normalizeStatusRun(status: OrganizeStatus): OrganizeRun | null {
  const run = status.run;
  if (
    run
    && run.status === "undoing"
    && status.canUndo
    && run.errorCode
    && organizeCode(run.errorCode) === "rate_limited"
  ) {
    return { ...run, errorCode: "interrupted", resumeAt: null };
  }
  return run;
}

/** LIB-B45/B46/B56/B58/B59: owns the organize run state, its single-counter
 *  event stream, status reconciliation, result card, and UX-01 rollbacks. */
// reuse-ignore: owns the organize run/undo event stream, status reconciliation and result card
export function useOrganizeRun(
  port: LibraryPort,
  sessionId: string,
  dialogOpenRef: { readonly current: boolean },
) {
  const [run, setRun] = useState<OrganizeRun | null>(null);
  const [progress, setProgress] = useState<OrganizeProgress | null>(null);
  const [currentName, setCurrentName] = useState<string | null>(null);
  const [serviceCanUndo, setServiceCanUndo] = useState<boolean | null>(null);
  const [result, setResult] = useState<OrganizeResult | null>(null);
  const [error, setError] = useState("");
  const [popoverOpen, setPopoverOpenState] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [starting, setStarting] = useState(false);
  const [resuming, setResuming] = useState(false);
  const [undoBusy, setUndoBusy] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  const runRef = useRef<OrganizeRun | null>(null);
  runRef.current = run;
  const progressRef = useRef<OrganizeProgress | null>(null);
  progressRef.current = progress;
  const resultRef = useRef<OrganizeResult | null>(null);
  resultRef.current = result;
  const serviceCanUndoRef = useRef<boolean | null>(null);
  serviceCanUndoRef.current = serviceCanUndo;
  const currentNameRef = useRef<string | null>(null);
  currentNameRef.current = currentName;
  const popoverOpenRef = useRef(popoverOpen);
  popoverOpenRef.current = popoverOpen;

  // LIB-B58: highest seq seen from events or status; never reset while mounted.
  const lastSeq = useRef(0);
  const attemptEpoch = useRef(0);
  const startInFlight = useRef(false);
  const pendingEvents = useRef<OrganizeProgress[]>([]);
  const stoppingRef = useRef(false);
  const stopRequestedRef = useRef(false);
  const lastStatusRead = useRef(0);
  const latestIssuesRef = useRef<{ runId: string; issues: OrganizeIssue[]; issuesTotal: number } | null>(null);
  const mounted = useRef(true);

  const setRunBoth = useCallback((next: OrganizeRun | null) => {
    runRef.current = next;
    setRun((prev) => (sameRun(prev, next) ? prev : next));
  }, []);

  const setProgressBoth = useCallback((next: OrganizeProgress | null) => {
    progressRef.current = next;
    setProgress((prev) => (next === null ? null : sameProgress(prev, next) ? prev : next));
  }, []);

  const setResultBoth = useCallback((next: OrganizeResult | null) => {
    resultRef.current = next;
    setResult(next);
  }, []);

  const readStatus = useCallback(async (opts?: { syncProgress?: boolean }): Promise<OrganizeStatus | null> => {
    const epoch = attemptEpoch.current;
    lastStatusRead.current = Date.now();
    try {
      const raw = await port.organizeStatus({ expectedSessionId: sessionId });
      if (!mounted.current) return null;
      if (raw.seq < lastSeq.current) return null;
      if (startInFlight.current || epoch !== attemptEpoch.current) return null;
      const prevSeq = lastSeq.current;
      lastSeq.current = Math.max(lastSeq.current, raw.seq);
      const normalizedRun = normalizeStatusRun(raw);
      const status: OrganizeStatus = normalizedRun === raw.run ? raw : { ...raw, run: normalizedRun };
      if (normalizedRun) {
        latestIssuesRef.current = {
          runId: normalizedRun.runId,
          issues: status.issues,
          issuesTotal: status.issuesTotal,
        };
        const current = runRef.current;
        if (current === null || normalizedRun.runId === current.runId || current.runId === "") {
          setRunBoth(normalizedRun);
          currentNameRef.current = status.currentName;
          setCurrentName((prev) => (prev === status.currentName ? prev : status.currentName));
          serviceCanUndoRef.current = status.canUndo;
          setServiceCanUndo((prev) => (prev === status.canUndo ? prev : status.canUndo));
          if (opts?.syncProgress || progressRef.current === null || status.seq > prevSeq) {
            const nextProgress = organizeProgressFromStatus(status, sessionId);
            if (nextProgress) setProgressBoth(nextProgress);
          }
        }
      }
      return status;
    } catch {
      return null;
    }
  }, [port, sessionId, setRunBoth, setProgressBoth]);

  const finishRun = useCallback(async (event: OrganizeProgress, epoch: number) => {
    // A failed read keeps the numbers of the event; only the list is missing.
    const status = await readStatus();
    if (!mounted.current || attemptEpoch.current !== epoch) return;
    if (runRef.current && (runRef.current.runId !== event.runId || runRef.current.status !== event.status)) return;
    const { runId, moved, failed, skipped, done } = event;
    if (event.status === "done" || organizeEndedIncomplete({ status: event.status, errorCode: event.errorCode })) {
      setResultBoth({
        kind: "done",
        runId,
        moved,
        failed,
        skipped,
        issues: status?.issues ?? [],
        issuesTotal: status?.issuesTotal ?? 0,
      });
    } else if (event.status === "undone") {
      setResultBoth({ kind: "undone", runId, done, failed, undo: status?.undo ?? null });
    }
  }, [readStatus, setResultBoth]);

  const applyEvent = useCallback((event: OrganizeProgress) => {
    setProgressBoth(event);
    const current = runRef.current;
    if (current) {
      const nextError = event.errorCode ?? null;
      const nextResumeAt = nextError && organizeCode(nextError) === "rate_limited" ? current.resumeAt : null;
      if (
        current.status !== event.status
        || (current.errorCode ?? null) !== nextError
        || (current.resumeAt ?? null) !== (nextResumeAt ?? null)
      ) {
        setRunBoth({
          ...current,
          status: event.status,
          errorCode: nextError,
          resumeAt: nextResumeAt,
        });
      }
    } else {
      void readStatus();
    }
    const view = organizeRunView({ status: event.status, errorCode: event.errorCode });
    if (view === "waiting" || view === "undoWaiting") {
      void readStatus();
    } else if (view === "done" || view === "undone" || view === "stopped" || view === "failed" || view === "undoStopped") {
      serviceCanUndoRef.current = null;
      setServiceCanUndo(null);
      void finishRun(event, attemptEpoch.current);
    } else if ((popoverOpenRef.current || dialogOpenRef.current) && Date.now() - lastStatusRead.current >= STATUS_READ_SPACING_MS) {
      void readStatus();
    }
  }, [dialogOpenRef, finishRun, readStatus, setProgressBoth, setRunBoth]);

  const receive = useCallback((event: OrganizeProgress) => {
    if (event.sessionId !== sessionId) return;
    if (startInFlight.current) {
      pendingEvents.current.push(event);
      return;
    }
    const current = runRef.current;
    if (current && current.runId !== "" && event.runId !== current.runId) return;
    if (event.seq <= lastSeq.current) return;
    lastSeq.current = event.seq;
    applyEvent(event);
  }, [sessionId, applyEvent]);

  // LIB-B58: subscribe first, then read status so no terminal event is lost on mount.
  useEffect(() => {
    mounted.current = true;
    let live = true;
    let unsub: (() => void) | null = null;
    void (async () => {
      const off = await port.onOrganizeProgress(receive);
      if (!live) {
        off();
        return;
      }
      unsub = off;
      await readStatus({ syncProgress: true });
    })();
    return () => {
      live = false;
      mounted.current = false;
      unsub?.();
    };
  }, [port, sessionId, readStatus, receive]);

  const view = organizeRunView(run);
  const waiting = view === "waiting" || view === "undoWaiting";
  const resumeAt = run?.resumeAt ?? null;

  useEffect(() => {
    if (!waiting || resumeAt === null) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [waiting, resumeAt]);

  const setPopoverOpen = useCallback((next: boolean) => {
    popoverOpenRef.current = next;
    setPopoverOpenState(next);
    if (next && organizeRunActive(organizeRunView(runRef.current))) {
      void readStatus();
    }
  }, [readStatus]);

  const sendStop = useCallback(async (runId: string | null) => {
    stoppingRef.current = true;
    setStopping(true);
    setError("");
    try {
      await port.organizeStop({ expectedSessionId: sessionId, runId });
    } catch {
      if (mounted.current) setError(text.stopFailed);
    } finally {
      stoppingRef.current = false;
      if (mounted.current) setStopping(false);
    }
  }, [port, sessionId]);

  const flushAndReconcile = useCallback((runId: string) => {
    startInFlight.current = false;
    let appliedAny = false;
    const buffered = pendingEvents.current.splice(0);
    for (const event of buffered) {
      if (event.runId !== runId || event.seq <= lastSeq.current) continue;
      lastSeq.current = event.seq;
      appliedAny = true;
      applyEvent(event);
    }
    if (stopRequestedRef.current) {
      stopRequestedRef.current = false;
      void sendStop(runId);
    }
    // LIB-B58: read status once after every accepted start/resume/undo to settle idempotent calls.
    void readStatus({ syncProgress: !appliedAny });
  }, [applyEvent, readStatus, sendStop]);

  const startRun = useCallback(async (
    plan: OrganizePlan,
    selectedRowIds: string[],
    onBeforeStart: () => void,
    onRollback: (message: string) => void,
  ) => {
    if (selectedRowIds.length === 0 || startInFlight.current) return;
    const previous = runRef.current;
    const previousProgress = progressRef.current;
    const previousResult = resultRef.current;
    const previousCanUndo = serviceCanUndoRef.current;
    const previousName = currentNameRef.current;
    attemptEpoch.current += 1;
    startInFlight.current = true;
    stopRequestedRef.current = false;
    pendingEvents.current = [];
    setStarting(true);
    setError("");
    setResultBoth(null);
    serviceCanUndoRef.current = null;
    setServiceCanUndo(null);
    currentNameRef.current = null;
    setCurrentName(null);
    const stamp = Date.now();
    const optimistic: OrganizeRun = {
      runId: "",
      planId: plan.planId,
      status: "running",
      destinationId: plan.destinationId,
      allTogether: plan.allTogether,
      createdAt: stamp,
      startedAt: stamp,
      updatedAt: stamp,
      errorCode: null,
      resumeAt: null,
    };
    setRunBoth(optimistic);
    setProgressBoth({
      sessionId,
      runId: "",
      seq: lastSeq.current,
      status: "running",
      total: selectedRowIds.length,
      done: 0,
      moved: 0,
      skipped: 0,
      failed: 0,
      errorCode: null,
    });
    onBeforeStart();
    try {
      const { runId } = await port.organizeStart({ expectedSessionId: sessionId, planId: plan.planId, selectedRowIds });
      if (!mounted.current) return;
      setRunBoth({ ...optimistic, runId });
      flushAndReconcile(runId);
    } catch (caught) {
      if (!mounted.current) return;
      startInFlight.current = false;
      pendingEvents.current = [];
      if (stopRequestedRef.current) {
        stopRequestedRef.current = false;
        stoppingRef.current = false;
        setStopping(false);
      }
      setRunBoth(previous);
      setProgressBoth(previousProgress);
      setResultBoth(previousResult);
      serviceCanUndoRef.current = previousCanUndo;
      setServiceCanUndo(previousCanUndo);
      currentNameRef.current = previousName;
      setCurrentName(previousName);
      onRollback(organizeRefusalText(caught, text.startFailed));
    } finally {
      if (mounted.current) setStarting(false);
    }
  }, [port, sessionId, setRunBoth, setProgressBoth, setResultBoth, flushAndReconcile]);

  const stop = useCallback(async () => {
    if (stoppingRef.current) return;
    if (startInFlight.current) {
      stopRequestedRef.current = true;
      stoppingRef.current = true;
      setStopping(true);
      setError("");
      return;
    }
    const current = runRef.current;
    if (!current) return;
    await sendStop(current.runId || null);
  }, [sendStop]);

  const resume = useCallback(async () => {
    const current = runRef.current;
    if (!current || startInFlight.current) return;
    const previousProgress = progressRef.current;
    const previousResult = resultRef.current;
    const previousCanUndo = serviceCanUndoRef.current;
    const previousName = currentNameRef.current;
    attemptEpoch.current += 1;
    startInFlight.current = true;
    stopRequestedRef.current = false;
    pendingEvents.current = [];
    setResuming(true);
    setError("");
    setResultBoth(null);
    serviceCanUndoRef.current = null;
    setServiceCanUndo(null);
    currentNameRef.current = null;
    setCurrentName(null);
    const optimistic: OrganizeRun = { ...current, status: "running", errorCode: null, resumeAt: null };
    setRunBoth(optimistic);
    if (previousProgress) setProgressBoth({ ...previousProgress, status: "running", errorCode: null });
    try {
      const { runId } = await port.organizeResume({ expectedSessionId: sessionId });
      if (!mounted.current) return;
      setRunBoth({ ...optimistic, runId });
      flushAndReconcile(runId);
    } catch (caught) {
      if (!mounted.current) return;
      startInFlight.current = false;
      pendingEvents.current = [];
      if (stopRequestedRef.current) {
        stopRequestedRef.current = false;
        stoppingRef.current = false;
        setStopping(false);
      }
      setRunBoth(current);
      setProgressBoth(previousProgress);
      setResultBoth(previousResult);
      serviceCanUndoRef.current = previousCanUndo;
      setServiceCanUndo(previousCanUndo);
      currentNameRef.current = previousName;
      setCurrentName(previousName);
      setError(organizeRefusalText(caught, text.resumeFailed));
    } finally {
      if (mounted.current) setResuming(false);
    }
  }, [port, sessionId, setRunBoth, setProgressBoth, setResultBoth, flushAndReconcile]);

  /** LIB-B46: undo is a run like the forward one; the same entry continues a
   *  stopped undo (继续撤销), never 继续整理. */
  const undoRun = useCallback(async () => {
    const current = runRef.current;
    if (!current || startInFlight.current || undoBusy) return;
    const previousProgress = progressRef.current;
    const previousResult = resultRef.current;
    const previousCanUndo = serviceCanUndoRef.current;
    const previousName = currentNameRef.current;
    attemptEpoch.current += 1;
    startInFlight.current = true;
    stopRequestedRef.current = false;
    pendingEvents.current = [];
    setUndoBusy(true);
    setError("");
    setResultBoth(null);
    serviceCanUndoRef.current = null;
    setServiceCanUndo(null);
    currentNameRef.current = null;
    setCurrentName(null);
    const optimistic: OrganizeRun = { ...current, status: "undoing", errorCode: null, resumeAt: null };
    setRunBoth(optimistic);
    if (previousProgress) setProgressBoth({ ...previousProgress, status: "undoing", done: 0, errorCode: null });
    try {
      const { runId } = await port.organizeUndo({ expectedSessionId: sessionId });
      if (!mounted.current) return;
      setRunBoth({ ...optimistic, runId });
      flushAndReconcile(runId);
    } catch (caught) {
      if (!mounted.current) return;
      startInFlight.current = false;
      pendingEvents.current = [];
      if (stopRequestedRef.current) {
        stopRequestedRef.current = false;
        stoppingRef.current = false;
        setStopping(false);
      }
      setRunBoth(current);
      setProgressBoth(previousProgress);
      setResultBoth(previousResult);
      serviceCanUndoRef.current = previousCanUndo;
      setServiceCanUndo(previousCanUndo);
      currentNameRef.current = previousName;
      setCurrentName(previousName);
      setError(organizeRefusalText(caught, text.undoFailed));
    } finally {
      if (mounted.current) setUndoBusy(false);
    }
  }, [port, sessionId, undoBusy, setRunBoth, setProgressBoth, setResultBoth, flushAndReconcile]);

  /** ORGUI-12: open the result card for a stopped-with-failures run on demand. */
  const openResult = useCallback(() => {
    const current = runRef.current;
    if (!current || !organizeEndedIncomplete(current)) return;
    const counts = progressRef.current;
    const cached = latestIssuesRef.current?.runId === current.runId ? latestIssuesRef.current : null;
    setResultBoth({
      kind: "done",
      runId: current.runId,
      moved: counts?.moved ?? 0,
      failed: counts?.failed ?? 0,
      skipped: counts?.skipped ?? 0,
      issues: cached?.issues ?? [],
      issuesTotal: cached?.issuesTotal ?? 0,
    });
    if (!cached) {
      const epoch = attemptEpoch.current;
      void readStatus().then((status) => {
        if (!mounted.current || attemptEpoch.current !== epoch || !status?.run || status.run.runId !== current.runId) return;
        setResultBoth({
          kind: "done",
          runId: current.runId,
          moved: status.counts.moved,
          failed: status.counts.failed,
          skipped: status.counts.skipped,
          issues: status.issues,
          issuesTotal: status.issuesTotal,
        });
      });
    }
  }, [readStatus, setResultBoth]);

  const dismissResult = useCallback(() => setResultBoth(null), [setResultBoth]);

  return {
    run, runRef, view, waiting, resumeAt, now, progress, currentName, serviceCanUndo,
    result, error, popoverOpen, setPopoverOpen,
    stopping, starting, resuming, undoBusy,
    startRun, stop, resume, undoRun, openResult, dismissResult,
  };
}
