import { useCallback, useEffect, useRef, useState } from "react";
import type { ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import type {
  LibraryPort,
  OrganizeIssue,
  OrganizePlan,
  OrganizeProgress,
  OrganizeRow,
  OrganizeRun,
  OrganizeStatus,
  OrganizeUndoResult,
} from "../../../domain/library";
import { ORGANIZE_PLAN_PAGE_LIMIT } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { isRefusedInputError } from "../../../domain/portError";
import {
  organizeCanContinueUndo,
  organizeCanResume,
  organizeCanUndo,
  organizeCode,
  organizeEndedIncomplete,
  organizeIsUndo,
  organizeProgressFromStatus,
  organizeRefusalText,
  organizeRunActive,
  organizeRunView,
  splitOrganizeRows,
} from "./reasons";

const text = zhCN.library.organize;
const STATUS_READ_SPACING_MS = 800;

export interface OrganizeFolder { id: string; name: string }
export interface OrganizeDestination { id: string; name: string; path: string }

export type OrganizeResult =
  | { kind: "done"; runId: string; moved: number; failed: number; skipped: number; issues: OrganizeIssue[]; issuesTotal: number }
  | { kind: "undone"; runId: string; done: number; failed: number; undo: OrganizeUndoResult | null };

export interface OrganizeMenuAction { id: string; label: string; onClick: () => void }

interface UseOrganizeOptions {
  listDirectory: ImportBrowserOptions["listDirectory"];
  resolveFolder?: (id: string) => Promise<{ name: string; path: string }>;
}

/** LIB-B34..B47: the organize dialog, its run and its undo. The run belongs to
 *  the service: closing the dialog never stops it, the header popover carries
 *  its state, and every click shows its effect in the same frame (UX-01). */
// reuse-ignore: the organize run lifecycle (plan, ticks, run, undo, events); FolderPickerDialog only picks one target folder
export function useOrganize(port: LibraryPort, sessionId: string, options: UseOrganizeOptions) {
  const session = { expectedSessionId: sessionId };
  const [dialogOpen, setDialogOpen] = useState(false);
  const [sourcePickerOpen, setSourcePickerOpen] = useState(false);
  const [destinationPickerOpen, setDestinationPickerOpen] = useState(false);
  const [folders, setFolders] = useState<OrganizeFolder[]>([]);
  const [destination, setDestination] = useState<OrganizeDestination | null>(null);
  const [allTogether, setAllTogether] = useState(true);
  const [ownFolders, setOwnFolders] = useState(true);
  const [plan, setPlan] = useState<OrganizePlan | null>(null);
  const [rows, setRows] = useState<OrganizeRow[]>([]);
  const [planState, setPlanState] = useState<"idle" | "loading" | "ready" | "error">("idle");
  const [ticks, setTicks] = useState<ReadonlySet<string>>(() => new Set());
  const [run, setRun] = useState<OrganizeRun | null>(null);
  const [progress, setProgress] = useState<OrganizeProgress | null>(null);
  const [currentName, setCurrentName] = useState<string | null>(null);
  const [serviceCanUndo, setServiceCanUndo] = useState<boolean | null>(null);
  const [result, setResult] = useState<OrganizeResult | null>(null);
  const [error, setError] = useState("");
  const [dialogError, setDialogError] = useState("");
  const [popoverOpen, setPopoverOpen] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [starting, setStarting] = useState(false);
  const [resuming, setResuming] = useState(false);
  const [undoBusy, setUndoBusy] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  const runRef = useRef<OrganizeRun | null>(null);
  runRef.current = run;
  const popoverOpenRef = useRef(popoverOpen);
  popoverOpenRef.current = popoverOpen;
  const dialogOpenRef = useRef(dialogOpen);
  dialogOpenRef.current = dialogOpen;
  const ownFoldersRef = useRef(ownFolders);
  ownFoldersRef.current = ownFolders;
  const foldersRef = useRef(folders);
  foldersRef.current = folders;
  const destinationRef = useRef(destination);
  destinationRef.current = destination;
  const lastSeq = useRef(0);
  const startInFlight = useRef(false);
  const pendingEvents = useRef<OrganizeProgress[]>([]);
  const planGeneration = useRef(0);
  const lastStatusRead = useRef(0);
  const mounted = useRef(true);
  const optionsRef = useRef(options);
  optionsRef.current = options;

  const setRunBoth = useCallback((next: OrganizeRun | null) => {
    runRef.current = next;
    setRun(next);
  }, []);

  const readStatus = useCallback(async (): Promise<OrganizeStatus | null> => {
    lastStatusRead.current = Date.now();
    try {
      const status = await port.organizeStatus(session);
      if (!mounted.current) return null;
      const current = runRef.current;
      if (status.run && !startInFlight.current && (current === null || status.run.runId === current.runId || current.runId === "")) {
        runRef.current = status.run;
        setRun(status.run);
        setCurrentName(status.currentName);
        setServiceCanUndo(status.canUndo);
      }
      return status;
    } catch {
      return null;
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [port, sessionId]);

  const finishRun = useCallback(async (event: OrganizeProgress) => {
    // A failed read keeps the numbers of the event; only the list is missing.
    const status = await readStatus();
    if (!mounted.current) return;
    const { runId, moved, failed, skipped, done } = event;
    if (event.status === "done" || organizeEndedIncomplete({ status: event.status, errorCode: event.errorCode })) {
      setResult({ kind: "done", runId, moved, failed, skipped, issues: status?.issues ?? [], issuesTotal: status?.issuesTotal ?? 0 });
    } else if (event.status === "undone") {
      setResult({ kind: "undone", runId, done, failed, undo: status?.undo ?? null });
    }
  }, [readStatus]);

  const applyEvent = useCallback((event: OrganizeProgress) => {
    setProgress(event);
    const current = runRef.current;
    if (current) {
      const next: OrganizeRun = {
        ...current,
        status: event.status,
        errorCode: event.errorCode ?? null,
        resumeAt: event.errorCode && organizeCode(event.errorCode) === "rate_limited" ? current.resumeAt : null,
      };
      runRef.current = next;
      setRun(next);
    } else {
      void readStatus();
    }
    const view = organizeRunView({ status: event.status, errorCode: event.errorCode });
    if (view === "waiting" || view === "undoWaiting") {
      void readStatus();
    } else if (view === "done" || view === "undone" || view === "stopped" || view === "failed" || view === "undoStopped") {
      setServiceCanUndo(null);
      void finishRun(event);
    } else if ((popoverOpenRef.current || dialogOpenRef.current) && Date.now() - lastStatusRead.current >= STATUS_READ_SPACING_MS) {
      void readStatus();
    }
  }, [finishRun, readStatus]);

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
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId, applyEvent]);

  useEffect(() => {
    mounted.current = true;
    void readStatus().then((status) => {
      if (!mounted.current || !status?.run) return;
      lastSeq.current = 0;
      setProgress(organizeProgressFromStatus(status, sessionId));
    });
    const off = port.onOrganizeProgress(receive);
    return () => {
      mounted.current = false;
      void off.then((stop) => stop());
    };
  }, [port, sessionId, readStatus, receive]);

  const view = organizeRunView(run);
  const active = organizeRunActive(view);
  const undo = organizeIsUndo(view);
  const waiting = view === "waiting" || view === "undoWaiting";
  const resumeAt = run?.resumeAt ?? null;

  useEffect(() => {
    if (!waiting || resumeAt === null) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [waiting, resumeAt]);

  const initTicks = useCallback((pageRows: readonly OrganizeRow[], reset: boolean) => {
    setTicks((old) => {
      const next = reset ? new Set<string>() : new Set(old);
      for (const row of pageRows) {
        if (row.ticked && (ownFoldersRef.current || row.decision !== "own_folder")) next.add(row.rowId);
      }
      return next;
    });
  }, []);

  const loadPlan = useCallback(async (folderList: readonly OrganizeFolder[], dest: OrganizeDestination, together: boolean) => {
    const generation = ++planGeneration.current;
    setPlanState("loading");
    setDialogError("");
    try {
      const first = await port.organizePlan({
        expectedSessionId: sessionId,
        folderIds: folderList.map((folder) => folder.id),
        destinationId: dest.id,
        allTogether: together,
      });
      if (!mounted.current || generation !== planGeneration.current) return;
      setPlan(first);
      setRows(first.rows);
      initTicks(first.rows, true);
      setPlanState("ready");
      let cursor = first.nextCursor;
      let accumulated = first.rows;
      while (cursor !== null) {
        const page = await port.organizePlanPage({ expectedSessionId: sessionId, planId: first.planId, cursor, limit: ORGANIZE_PLAN_PAGE_LIMIT });
        if (!mounted.current || generation !== planGeneration.current) return;
        accumulated = [...accumulated, ...page.rows];
        setRows(accumulated);
        initTicks(page.rows, false);
        cursor = page.nextCursor;
      }
    } catch (error) {
      if (!mounted.current || generation !== planGeneration.current) return;
      setPlanState("error");
      setDialogError(isRefusedInputError(error) ? text.destinationInvalid : text.planFailed);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [port, sessionId, initTicks]);

  const resolveDestination = useCallback(async (folder: OrganizeFolder): Promise<OrganizeDestination> => {
    try {
      const resolved = await optionsRef.current.resolveFolder?.(folder.id);
      if (resolved) return { id: folder.id, name: resolved.name, path: resolved.path };
    } catch { /* the name alone still names the folder */ }
    return { id: folder.id, name: folder.name, path: folder.name };
  }, []);

  /** LIB-B34: the default destination is the first picked folder with loose videos. */
  const defaultDestination = useCallback(async (folderList: readonly OrganizeFolder[]): Promise<OrganizeFolder> => {
    for (const folder of folderList) {
      try {
        const page = await optionsRef.current.listDirectory({ parentId: folder.id, expectedSessionId: sessionId, localOnly: true, foldersFirst: true });
        if (page.items.some((entry) => entry.kind === "file" && entry.category === "video")) return folder;
      } catch { /* an unreadable folder is not the default */ }
    }
    return folderList[0]!;
  }, [sessionId]);

  const confirmSources = useCallback(async (picked: readonly OrganizeFolder[]) => {
    if (picked.length === 0) return;
    setSourcePickerOpen(false);
    const next = [...picked];
    setFolders(next);
    foldersRef.current = next;
    setDialogOpen(true);
    setPlanState("loading");
    const folder = await defaultDestination(picked);
    const dest = await resolveDestination(folder);
    if (!mounted.current) return;
    setDestination(dest);
    destinationRef.current = dest;
    void loadPlan(picked, dest, allTogether);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [defaultDestination, resolveDestination, loadPlan, allTogether]);

  const confirmDestination = useCallback((target: { id: string | null; name: string }) => {
    if (target.id === null) return;
    setDestinationPickerOpen(false);
    const dest: OrganizeDestination = { id: target.id, name: target.name, path: target.name };
    setDestination(dest);
    destinationRef.current = dest;
    void resolveDestination({ id: target.id, name: target.name }).then((resolved) => {
      if (!mounted.current || destinationRef.current?.id !== resolved.id) return;
      setDestination(resolved);
      destinationRef.current = resolved;
    });
    void loadPlan(foldersRef.current, dest, allTogether);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [resolveDestination, loadPlan, allTogether]);

  const changeAllTogether = useCallback((value: boolean) => {
    setAllTogether(value);
    const dest = destinationRef.current;
    if (dest && foldersRef.current.length > 0) void loadPlan(foldersRef.current, dest, value);
  }, [loadPlan]);

  const changeOwnFolders = useCallback((value: boolean) => {
    setOwnFolders(value);
    ownFoldersRef.current = value;
    setTicks((old) => {
      const next = new Set(old);
      for (const row of rows) {
        if (row.decision !== "own_folder") continue;
        if (value) next.add(row.rowId);
        else next.delete(row.rowId);
      }
      return next;
    });
  }, [rows]);

  const toggleRow = useCallback((rowId: string) => {
    setTicks((old) => {
      const next = new Set(old);
      if (next.has(rowId)) next.delete(rowId);
      else next.add(rowId);
      return next;
    });
  }, []);

  const openOrganize = useCallback(() => {
    if (organizeRunActive(organizeRunView(runRef.current))) {
      setDialogOpen(true);
      return;
    }
    if (foldersRef.current.length === 0) {
      setSourcePickerOpen(true);
      return;
    }
    setDialogOpen(true);
    const dest = destinationRef.current;
    if (dest) void loadPlan(foldersRef.current, dest, allTogether);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loadPlan, allTogether]);

  const flushPending = useCallback((runId: string) => {
    startInFlight.current = false;
    const buffered = pendingEvents.current.splice(0);
    for (const event of buffered) {
      if (event.runId !== runId || event.seq <= lastSeq.current) continue;
      lastSeq.current = event.seq;
      applyEvent(event);
    }
  }, [applyEvent]);

  const groups = splitOrganizeRows(rows);
  const selectedCount = rows.reduce((count, row) => count + (ticks.has(row.rowId) ? 1 : 0), 0);

  /** UX-01: the running state stands in the same frame; a refusal rolls the
   *  dialog back open with the error in the page. */
  const start = useCallback(async () => {
    if (!plan || selectedCount === 0 || startInFlight.current) return;
    const selectedRowIds = rows.filter((row) => ticks.has(row.rowId)).map((row) => row.rowId);
    const previous = runRef.current;
    const previousProgress = progress;
    startInFlight.current = true;
    pendingEvents.current = [];
    lastSeq.current = 0;
    setStarting(true);
    setError("");
    setDialogError("");
    setResult(null);
    const previousCanUndo = serviceCanUndo;
    const previousName = currentName;
    setServiceCanUndo(null);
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
    setProgress({ sessionId, runId: "", seq: 0, status: "running", total: selectedRowIds.length, done: 0, moved: 0, skipped: 0, failed: 0, errorCode: null });
    setDialogOpen(false);
    try {
      const { runId } = await port.organizeStart({ expectedSessionId: sessionId, planId: plan.planId, selectedRowIds });
      if (!mounted.current) return;
      setRunBoth({ ...optimistic, runId });
      flushPending(runId);
    } catch (error) {
      if (!mounted.current) return;
      startInFlight.current = false;
      pendingEvents.current = [];
      setRunBoth(previous);
      setProgress(previousProgress);
      setServiceCanUndo(previousCanUndo);
      setCurrentName(previousName);
      setDialogOpen(true);
      setDialogError(organizeRefusalText(error, text.startFailed));
    } finally {
      if (mounted.current) setStarting(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [plan, rows, ticks, selectedCount, port, sessionId, progress, serviceCanUndo, currentName, setRunBoth, flushPending]);

  const stop = useCallback(async () => {
    const current = runRef.current;
    if (!current || stopping) return;
    setStopping(true);
    setError("");
    try {
      await port.organizeStop({ expectedSessionId: sessionId, runId: current.runId || null });
    } catch {
      if (mounted.current) setError(text.stopFailed);
    } finally {
      if (mounted.current) setStopping(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [port, sessionId, stopping]);

  const resume = useCallback(async () => {
    const current = runRef.current;
    if (!current || startInFlight.current) return;
    startInFlight.current = true;
    pendingEvents.current = [];
    lastSeq.current = 0;
    setResuming(true);
    setError("");
    setResult(null);
    const previousCanUndo = serviceCanUndo;
    setServiceCanUndo(null);
    setCurrentName(null);
    const optimistic: OrganizeRun = { ...current, status: "running", errorCode: null, resumeAt: null };
    setRunBoth(optimistic);
    setProgress((old) => old ? { ...old, status: "running", errorCode: null } : old);
    try {
      const { runId } = await port.organizeResume(session);
      if (!mounted.current) return;
      setRunBoth({ ...optimistic, runId });
      flushPending(runId);
    } catch (error) {
      if (!mounted.current) return;
      startInFlight.current = false;
      pendingEvents.current = [];
      setRunBoth(current);
      setProgress((old) => old ? { ...old, status: current.status, errorCode: current.errorCode ?? null } : old);
      setServiceCanUndo(previousCanUndo);
      setError(organizeRefusalText(error, text.resumeFailed));
    } finally {
      if (mounted.current) setResuming(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [port, sessionId, serviceCanUndo, setRunBoth, flushPending]);

  /** LIB-B46: undo is a run like the forward one; the same entry continues a
   *  stopped undo (继续撤销), never 继续整理. */
  const undoRun = useCallback(async () => {
    const current = runRef.current;
    if (!current || startInFlight.current || undoBusy) return;
    startInFlight.current = true;
    pendingEvents.current = [];
    lastSeq.current = 0;
    setUndoBusy(true);
    setError("");
    setResult(null);
    const previousCanUndo = serviceCanUndo;
    setServiceCanUndo(null);
    setCurrentName(null);
    const optimistic: OrganizeRun = { ...current, status: "undoing", errorCode: null, resumeAt: null };
    setRunBoth(optimistic);
    setProgress((old) => old ? { ...old, status: "undoing", done: 0, errorCode: null } : old);
    try {
      const { runId } = await port.organizeUndo(session);
      if (!mounted.current) return;
      setRunBoth({ ...optimistic, runId });
      flushPending(runId);
    } catch (error) {
      if (!mounted.current) return;
      startInFlight.current = false;
      pendingEvents.current = [];
      setRunBoth(current);
      setProgress((old) => old ? { ...old, status: current.status, errorCode: current.errorCode ?? null } : old);
      setServiceCanUndo(previousCanUndo);
      setError(organizeRefusalText(error, text.undoFailed));
    } finally {
      if (mounted.current) setUndoBusy(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [port, sessionId, undoBusy, serviceCanUndo, setRunBoth, flushPending]);

  const dismissResult = useCallback(() => setResult(null), []);

  const canResume = organizeCanResume(run) && !active;
  const canContinueUndo = organizeCanContinueUndo(run) && !active;
  const canUndo = organizeCanUndo(run, serviceCanUndo, progress?.moved ?? 0);

  const menuActions: OrganizeMenuAction[] = [];
  if (canResume) menuActions.push({ id: "organize-resume", label: text.resume, onClick: () => void resume() });
  if (canContinueUndo) menuActions.push({ id: "organize-continue-undo", label: text.resumeUndo, onClick: () => void undoRun() });
  if (canUndo) menuActions.push({ id: "organize-undo", label: text.undo, onClick: () => void undoRun() });

  const progressVisible = active || canResume || canContinueUndo;
  const progressLabel = active
    ? (undo ? text.undoing : text.running)
    : canContinueUndo ? text.undoStoppedLabel : organizeEndedIncomplete(run) ? text.incompleteLabel : text.stoppedLabel;
  const progressFailed = !active && run?.errorCode != null && run.errorCode !== "stopped";

  const movingName = active && !undo ? currentName : null;
  const waitingClock = waiting && resumeAt !== null ? Math.max(0, resumeAt - now) : null;

  return {
    dialogOpen, setDialogOpen,
    sourcePickerOpen, setSourcePickerOpen,
    destinationPickerOpen, setDestinationPickerOpen,
    folders, destination, allTogether, ownFolders,
    plan, rows, groups, planState, ticks, selectedCount,
    run, view, active, undo, waiting, waitingClock, progress, currentName: movingName,
    result, error, dialogError, popoverOpen, setPopoverOpen, stopping, starting, resuming, undoBusy,
    canResume, canContinueUndo, canUndo, menuActions,
    progressVisible, progressLabel, progressFailed,
    openOrganize, confirmSources, confirmDestination, changeAllTogether, changeOwnFolders,
    toggleRow, start, stop, resume, undoRun, dismissResult,
    retryPlan: () => {
      const dest = destinationRef.current;
      if (dest) void loadPlan(foldersRef.current, dest, allTogether);
    },
  };
}

export type OrganizeModel = ReturnType<typeof useOrganize>;
