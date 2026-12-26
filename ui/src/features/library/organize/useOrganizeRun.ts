import { useCallback, useEffect, useRef, useState } from "react";
import type {
  LibraryPort,
  OrganizeCounts,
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
  type OrganizeRunView,
} from "./reasons";

const text = zhCN.library.organize;
const STATUS_READ_SPACING_MS = 800;

export type OrganizeResult =
  | { kind: "done"; runId: string; moved: number; failed: number; skipped: number; issues: OrganizeIssue[]; issuesTotal: number }
  | { kind: "undone"; runId: string; done: number; failed: number; undo: OrganizeUndoResult | null };

interface TerminalCache {
  epoch: number;
  runId: string;
  kind: "done" | "undone";
  issues: OrganizeIssue[];
  issuesTotal: number;
  undo: OrganizeUndoResult;
}

interface AttemptTerminal {
  epoch: number;
  runId: string;
  kind: "done" | "undone";
  hasDetails: boolean;
}

type TerminalInput =
  | { source: "status"; epoch: number; run: OrganizeRun; counts: OrganizeCounts; issues: OrganizeIssue[]; issuesTotal: number; undo: OrganizeUndoResult }
  | { source: "event"; epoch: number; event: OrganizeProgress };

interface AttemptSpec {
  setBusy: (busy: boolean) => void;
  optimisticRun: OrganizeRun;
  optimisticProgress: OrganizeProgress | null;
  command: () => Promise<{ runId: string }>;
  fallbackError: string;
  onBefore?: () => void;
  onRefused: (message: string) => void;
}

function sameProgress(prev: OrganizeProgress | null, next: OrganizeProgress): boolean {
  return prev !== null
    && prev.runId === next.runId && prev.status === next.status
    && prev.total === next.total && prev.done === next.done
    && prev.moved === next.moved && prev.skipped === next.skipped && prev.failed === next.failed
    && (prev.errorCode ?? null) === (next.errorCode ?? null);
}

function sameRun(prev: OrganizeRun | null, next: OrganizeRun | null): boolean {
  if (prev === next) return true;
  if (!prev || !next) return false;
  return prev.runId === next.runId && prev.planId === next.planId && prev.status === next.status
    && prev.destinationId === next.destinationId && prev.allTogether === next.allTogether
    && (prev.finishedAt ?? null) === (next.finishedAt ?? null)
    && (prev.errorCode ?? null) === (next.errorCode ?? null)
    && (prev.resumeAt ?? null) === (next.resumeAt ?? null);
}

/** LIB-B59 defense: an inactive undo (`canUndo: true`) never reads as waiting. */
function normalizeStatusRun(status: OrganizeStatus): OrganizeRun | null {
  const run = status.run;
  if (run && run.status === "undoing" && status.canUndo && run.errorCode && organizeCode(run.errorCode) === "rate_limited") {
    return { ...run, errorCode: "interrupted", resumeAt: null };
  }
  return run;
}

function isTerminalView(view: OrganizeRunView): boolean {
  return view === "done" || view === "undone" || view === "stopped" || view === "failed" || view === "undoStopped";
}

function terminalResultKind(state: Pick<OrganizeRun, "status" | "errorCode">): "done" | "undone" | null {
  if (state.status === "done" || organizeEndedIncomplete(state)) return "done";
  return state.status === "undone" ? "undone" : null;
}

function buildResult(
  kind: "done" | "undone",
  runId: string,
  counts: Pick<OrganizeCounts, "done" | "moved" | "failed" | "skipped">,
  details: { issues: OrganizeIssue[]; issuesTotal: number; undo: OrganizeUndoResult | null } | null,
): OrganizeResult {
  if (kind === "done") {
    return {
      kind: "done",
      runId,
      moved: counts.moved,
      failed: counts.failed,
      skipped: counts.skipped,
      issues: details?.issues ?? [],
      issuesTotal: details?.issuesTotal ?? 0,
    };
  }
  return { kind: "undone", runId, done: counts.done, failed: counts.failed, undo: details?.undo ?? null };
}

/** LIB-B45/B46/B56/B58/B59/B62..B64: owns the organize run state, its single-counter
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
  // LIB-B62/B63: per-attempt tracking for terminal card delivery and terminal issue lists.
  const followedAttemptRef = useRef(false);
  const terminalDeliveredRef = useRef<AttemptTerminal | null>(null);
  const terminalCacheRef = useRef<TerminalCache | null>(null);
  const sessionIdRef = useRef(sessionId);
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

  const setMetaBoth = useCallback((name: string | null, canUndo: boolean | null) => {
    currentNameRef.current = name;
    setCurrentName((prev) => (prev === name ? prev : name));
    serviceCanUndoRef.current = canUndo;
    setServiceCanUndo((prev) => (prev === canUndo ? prev : canUndo));
  }, []);

  const markActive = useCallback(() => {
    if (terminalDeliveredRef.current !== null || terminalCacheRef.current !== null) {
      attemptEpoch.current += 1;
      terminalDeliveredRef.current = null;
      terminalCacheRef.current = null;
    }
    followedAttemptRef.current = true;
  }, []);

  // LIB-B62/B63: single terminal decision shared by event and status paths.
  const reconcileTerminal = useCallback((input: TerminalInput) => {
    const state = input.source === "status" ? input.run : input.event;
    const kind = terminalResultKind(state);
    if (kind === null) return;
    const runId = state.runId;
    if (input.source === "status") {
      terminalCacheRef.current = {
        epoch: input.epoch, runId, kind,
        issues: input.issues, issuesTotal: input.issuesTotal, undo: input.undo,
      };
    }
    if (!followedAttemptRef.current) return;

    const delivered = terminalDeliveredRef.current;
    if (delivered && delivered.epoch === input.epoch && delivered.runId === runId && delivered.kind === kind) {
      if (input.source === "status" && !delivered.hasDetails) {
        delivered.hasDetails = true;
        const open = resultRef.current;
        if (open && open.runId === runId && open.kind === kind) {
          setResultBoth(
            open.kind === "done"
              ? { ...open, issues: input.issues, issuesTotal: input.issuesTotal }
              : { ...open, undo: input.undo },
          );
        }
      }
      return;
    }

    terminalDeliveredRef.current = { epoch: input.epoch, runId, kind, hasDetails: input.source === "status" };
    const counts = input.source === "status" ? input.counts : input.event;
    const details = input.source === "status" ? { issues: input.issues, issuesTotal: input.issuesTotal, undo: input.undo } : null;
    setResultBoth(buildResult(kind, runId, counts, details));
  }, [setResultBoth]);

  const readStatus = useCallback(async (opts?: { syncProgress?: boolean }): Promise<OrganizeStatus | null> => {
    const epoch = attemptEpoch.current;
    lastStatusRead.current = Date.now();
    try {
      const raw = await port.organizeStatus({ expectedSessionId: sessionId });
      if (!mounted.current || raw.seq < lastSeq.current) return null;
      if (startInFlight.current || epoch !== attemptEpoch.current) return null;
      const prevSeq = lastSeq.current;
      lastSeq.current = Math.max(lastSeq.current, raw.seq);
      const normalizedRun = normalizeStatusRun(raw);
      const status: OrganizeStatus = normalizedRun === raw.run ? raw : { ...raw, run: normalizedRun };
      if (normalizedRun) {
        const current = runRef.current;
        if (current === null || normalizedRun.runId === current.runId || current.runId === "") {
          setRunBoth(normalizedRun);
          setMetaBoth(status.currentName, status.canUndo);
          if (opts?.syncProgress || progressRef.current === null || status.seq > prevSeq) {
            const nextProgress = organizeProgressFromStatus(status, sessionId);
            if (nextProgress) setProgressBoth(nextProgress);
          }
          const nextView = organizeRunView(normalizedRun);
          if (organizeRunActive(nextView)) {
            markActive();
          } else if (isTerminalView(nextView)) {
            reconcileTerminal({
              source: "status", epoch: attemptEpoch.current, run: normalizedRun,
              counts: status.counts, issues: status.issues, issuesTotal: status.issuesTotal, undo: status.undo,
            });
          }
        }
      }
      return status;
    } catch {
      return null;
    }
  }, [port, sessionId, setRunBoth, setMetaBoth, setProgressBoth, markActive, reconcileTerminal]);

  const applyEvent = useCallback((event: OrganizeProgress) => {
    setProgressBoth(event);
    const current = runRef.current;
    if (current) {
      const nextError = event.errorCode ?? null;
      const nextResumeAt = nextError && organizeCode(nextError) === "rate_limited" ? current.resumeAt : null;
      if (current.status !== event.status || (current.errorCode ?? null) !== nextError || (current.resumeAt ?? null) !== (nextResumeAt ?? null)) {
        setRunBoth({ ...current, status: event.status, errorCode: nextError, resumeAt: nextResumeAt });
      }
    } else {
      void readStatus();
    }
    const nextView = organizeRunView({ status: event.status, errorCode: event.errorCode });
    if (organizeRunActive(nextView)) markActive();
    if (nextView === "waiting" || nextView === "undoWaiting") {
      void readStatus();
    } else if (isTerminalView(nextView)) {
      const epoch = attemptEpoch.current;
      const delivered = terminalDeliveredRef.current;
      const alreadyDetailed = delivered?.epoch === epoch && delivered.runId === event.runId && delivered.hasDetails;
      if (!alreadyDetailed) {
        serviceCanUndoRef.current = null;
        setServiceCanUndo(null);
        void readStatus().then(() => {
          if (!mounted.current || attemptEpoch.current !== epoch) return;
          if (runRef.current && (runRef.current.runId !== event.runId || runRef.current.status !== event.status)) return;
          reconcileTerminal({ source: "event", epoch, event });
        });
      }
    } else if ((popoverOpenRef.current || dialogOpenRef.current) && Date.now() - lastStatusRead.current >= STATUS_READ_SPACING_MS) {
      void readStatus();
    }
  }, [dialogOpenRef, markActive, readStatus, reconcileTerminal, setProgressBoth, setRunBoth]);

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
    if (sessionIdRef.current !== sessionId) {
      sessionIdRef.current = sessionId;
      attemptEpoch.current += 1;
      followedAttemptRef.current = false;
      terminalDeliveredRef.current = null;
      terminalCacheRef.current = null;
      setRunBoth(null);
      setProgressBoth(null);
      setResultBoth(null);
      setMetaBoth(null, null);
      setError("");
    }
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
  }, [port, sessionId, readStatus, receive, setMetaBoth, setProgressBoth, setResultBoth, setRunBoth]);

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
    if (next && organizeRunActive(organizeRunView(runRef.current))) void readStatus();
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
    let appliedTerminal = false;
    for (const event of pendingEvents.current.splice(0)) {
      if (event.runId !== runId || event.seq <= lastSeq.current) continue;
      lastSeq.current = event.seq;
      appliedAny = true;
      if (isTerminalView(organizeRunView({ status: event.status, errorCode: event.errorCode }))) appliedTerminal = true;
      applyEvent(event);
    }
    if (stopRequestedRef.current) {
      stopRequestedRef.current = false;
      void sendStop(runId);
    }
    // LIB-B58: read status once after every accepted start/resume/undo to settle idempotent calls.
    if (!appliedTerminal) void readStatus({ syncProgress: !appliedAny });
  }, [applyEvent, readStatus, sendStop]);

  // LIB-B62..B64: unified attempt shell for start, continue and undo.
  const beginAttempt = useCallback(async (spec: AttemptSpec) => {
    const prev = {
      run: runRef.current,
      progress: progressRef.current,
      result: resultRef.current,
      canUndo: serviceCanUndoRef.current,
      name: currentNameRef.current,
      followed: followedAttemptRef.current,
      delivered: terminalDeliveredRef.current,
      cache: terminalCacheRef.current,
    };
    attemptEpoch.current += 1;
    startInFlight.current = true;
    stopRequestedRef.current = false;
    pendingEvents.current = [];
    followedAttemptRef.current = true;
    terminalDeliveredRef.current = null;
    terminalCacheRef.current = null;
    spec.setBusy(true);
    setError("");
    setResultBoth(null);
    setMetaBoth(null, null);
    setRunBoth(spec.optimisticRun);
    if (spec.optimisticProgress !== null) setProgressBoth(spec.optimisticProgress);
    spec.onBefore?.();
    try {
      const { runId } = await spec.command();
      if (!mounted.current) {
        // LIB-B64: dispatch an already requested stop even if the page unmounted.
        startInFlight.current = false;
        pendingEvents.current = [];
        stoppingRef.current = false;
        if (stopRequestedRef.current) {
          stopRequestedRef.current = false;
          void port.organizeStop({ expectedSessionId: sessionId, runId }).catch(() => undefined);
        }
        return;
      }
      setRunBoth({ ...spec.optimisticRun, runId });
      flushAndReconcile(runId);
    } catch (caught) {
      startInFlight.current = false;
      pendingEvents.current = [];
      const hadStop = stopRequestedRef.current;
      stopRequestedRef.current = false;
      if (!mounted.current) {
        stoppingRef.current = false;
        return;
      }
      if (hadStop) {
        stoppingRef.current = false;
        setStopping(false);
      }
      const restoredEpoch = attemptEpoch.current;
      followedAttemptRef.current = prev.followed;
      terminalDeliveredRef.current = prev.delivered ? { ...prev.delivered, epoch: restoredEpoch } : null;
      terminalCacheRef.current = prev.cache ? { ...prev.cache, epoch: restoredEpoch } : null;
      setRunBoth(prev.run);
      setProgressBoth(prev.progress);
      setResultBoth(prev.result);
      setMetaBoth(prev.name, prev.canUndo);
      spec.onRefused(organizeRefusalText(caught, spec.fallbackError));
    } finally {
      if (mounted.current) spec.setBusy(false);
    }
  }, [port, sessionId, setMetaBoth, setRunBoth, setProgressBoth, setResultBoth, flushAndReconcile]);

  const startRun = useCallback(async (
    plan: OrganizePlan,
    selectedRowIds: string[],
    onBeforeStart: () => void,
    onRollback: (message: string) => void,
  ) => {
    if (selectedRowIds.length === 0 || startInFlight.current) return;
    const stamp = Date.now();
    await beginAttempt({
      setBusy: setStarting,
      optimisticRun: {
        runId: "", planId: plan.planId, status: "running",
        destinationId: plan.destinationId, allTogether: plan.allTogether,
        createdAt: stamp, startedAt: stamp, updatedAt: stamp, errorCode: null, resumeAt: null,
      },
      optimisticProgress: {
        sessionId, runId: "", seq: lastSeq.current, status: "running",
        total: selectedRowIds.length, done: 0, moved: 0, skipped: 0, failed: 0, errorCode: null,
      },
      command: () => port.organizeStart({ expectedSessionId: sessionId, planId: plan.planId, selectedRowIds }),
      fallbackError: text.startFailed,
      onBefore: onBeforeStart,
      onRefused: onRollback,
    });
  }, [beginAttempt, port, sessionId]);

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
    if (current) await sendStop(current.runId || null);
  }, [sendStop]);

  const resume = useCallback(async () => {
    const current = runRef.current;
    if (!current || startInFlight.current) return;
    const prevProgress = progressRef.current;
    await beginAttempt({
      setBusy: setResuming,
      optimisticRun: { ...current, status: "running", errorCode: null, resumeAt: null },
      optimisticProgress: prevProgress ? { ...prevProgress, status: "running", errorCode: null } : null,
      command: () => port.organizeResume({ expectedSessionId: sessionId }),
      fallbackError: text.resumeFailed,
      onRefused: setError,
    });
  }, [beginAttempt, port, sessionId]);

  /** LIB-B46: undo is a run like the forward one; the same entry continues a
   *  stopped undo (继续撤销), never 继续整理. */
  const undoRun = useCallback(async () => {
    const current = runRef.current;
    if (!current || startInFlight.current || undoBusy) return;
    const prevProgress = progressRef.current;
    await beginAttempt({
      setBusy: setUndoBusy,
      optimisticRun: { ...current, status: "undoing", errorCode: null, resumeAt: null },
      optimisticProgress: prevProgress ? { ...prevProgress, status: "undoing", done: 0, errorCode: null } : null,
      command: () => port.organizeUndo({ expectedSessionId: sessionId }),
      fallbackError: text.undoFailed,
      onRefused: setError,
    });
  }, [beginAttempt, port, sessionId, undoBusy]);

  /** ORGUI-12/LIB-B63: open the result card for a stopped-with-failures run on demand. */
  const openResult = useCallback(() => {
    const current = runRef.current;
    if (!current || !organizeEndedIncomplete(current)) return;
    const epoch = attemptEpoch.current;
    const counts = progressRef.current ?? { done: 0, moved: 0, failed: 0, skipped: 0 };
    const cache = terminalCacheRef.current;
    const cached = cache && cache.epoch === epoch && cache.runId === current.runId && cache.kind === "done" ? cache : null;
    setResultBoth(buildResult("done", current.runId, counts, cached));
    if (!cached) {
      void readStatus().then((status) => {
        if (!mounted.current || attemptEpoch.current !== epoch || !status?.run || status.run.runId !== current.runId) return;
        const open = resultRef.current;
        if (!open || open.kind !== "done" || open.runId !== current.runId) return;
        setResultBoth(buildResult("done", current.runId, status.counts, { issues: status.issues, issuesTotal: status.issuesTotal, undo: status.undo }));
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
