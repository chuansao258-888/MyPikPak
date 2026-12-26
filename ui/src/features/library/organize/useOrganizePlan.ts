import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ImportBrowserOptions } from "../../../components/import/useImportBrowser";
import type { LibraryPort, OrganizePlan, OrganizeRow } from "../../../domain/library";
import { ORGANIZE_PLAN_PAGE_LIMIT } from "../../../domain/library";
import { isRefusedInputError } from "../../../domain/portError";
import { zhCN } from "../../../locales/zh-CN";
import { splitOrganizeRows } from "./reasons";

const text = zhCN.library.organize;

export interface OrganizeFolder { id: string; name: string }
export interface OrganizeDestination { id: string; name: string; path: string }

export interface UseOrganizePlanOptions {
  listDirectory: ImportBrowserOptions["listDirectory"];
  resolveFolder?: (id: string) => Promise<{ name: string; path: string }>;
}

interface PlanChoice {
  generation: number;
  sessionId: string;
  folderIds: string[];
  destinationId: string;
  allTogether: boolean;
}

/** LIB-B34..B43/B60/B65/B66: single-flight plan creation with one latest waiting
 *  choice, destination resolution, pagination, and row ticks. */
// reuse-ignore: owns the organize plan pagination, destination resolution and row ticks
export function useOrganizePlan(port: LibraryPort, sessionId: string, options: UseOrganizePlanOptions) {
  const [sourcePickerOpen, setSourcePickerOpen] = useState(false);
  const [destinationPickerOpen, setDestinationPickerOpen] = useState(false);
  const [folders, setFolders] = useState<OrganizeFolder[]>([]);
  const [destination, setDestination] = useState<OrganizeDestination | null>(null);
  const [allTogether, setAllTogether] = useState(true);
  const [ownFolders, setOwnFolders] = useState(true);
  const [plan, setPlan] = useState<OrganizePlan | null>(null);
  const [rows, setRows] = useState<OrganizeRow[]>([]);
  const [planState, setPlanState] = useState<"idle" | "loading" | "ready" | "error">("idle");
  const [planComplete, setPlanComplete] = useState(false);
  const [ticks, setTicks] = useState<ReadonlySet<string>>(() => new Set());
  const [dialogError, setDialogError] = useState("");

  const ownFoldersRef = useRef(ownFolders);
  ownFoldersRef.current = ownFolders;
  const allTogetherRef = useRef(allTogether);
  allTogetherRef.current = allTogether;
  const foldersRef = useRef(folders);
  foldersRef.current = folders;
  const destinationRef = useRef(destination);
  destinationRef.current = destination;
  const sessionIdRef = useRef(sessionId);
  const planGeneration = useRef(0);
  // LIB-B66: serialize organizePlan so the latest choice always lands in core's single slot last.
  const planInFlight = useRef(false);
  const waitingChoice = useRef<PlanChoice | null>(null);
  const mounted = useRef(true);
  const optionsRef = useRef(options);
  optionsRef.current = options;

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      waitingChoice.current = null;
    };
  }, []);

  const cancelPendingPlan = useCallback(() => {
    planGeneration.current += 1;
    waitingChoice.current = null;
  }, []);

  useEffect(() => {
    if (sessionIdRef.current === sessionId) return;
    sessionIdRef.current = sessionId;
    cancelPendingPlan();
    setPlan(null);
    setRows([]);
    setPlanState("idle");
    setPlanComplete(false);
    setDialogError("");
    setDestination(null);
    destinationRef.current = null;
    setFolders([]);
    foldersRef.current = [];
  }, [sessionId, cancelPendingPlan]);

  const initTicks = useCallback((pageRows: readonly OrganizeRow[], reset: boolean) => {
    setTicks((old) => {
      const next = reset ? new Set<string>() : new Set(old);
      for (const row of pageRows) {
        if (row.ticked && (ownFoldersRef.current || row.decision !== "own_folder")) next.add(row.rowId);
      }
      return next;
    });
  }, []);

  const loadPages = useCallback(async (first: OrganizePlan, generation: number, planSessionId: string) => {
    try {
      let cursor = first.nextCursor;
      let accumulated = first.rows;
      while (cursor !== null) {
        const page = await port.organizePlanPage({
          expectedSessionId: planSessionId,
          planId: first.planId,
          cursor,
          limit: ORGANIZE_PLAN_PAGE_LIMIT,
        });
        if (!mounted.current || generation !== planGeneration.current) return;
        accumulated = [...accumulated, ...page.rows];
        setRows(accumulated);
        initTicks(page.rows, false);
        cursor = page.nextCursor;
      }
      if (!mounted.current || generation !== planGeneration.current) return;
      setPlanComplete(true);
    } catch (error) {
      if (!mounted.current || generation !== planGeneration.current) return;
      setPlanComplete(false);
      setPlanState("error");
      setDialogError(isRefusedInputError(error) ? text.destinationInvalid : text.planFailed);
    }
  }, [port, initTicks]);

  const drainPlanQueue = useCallback(async (initial: PlanChoice) => {
    planInFlight.current = true;
    let current: PlanChoice | null = initial;
    try {
      while (current !== null) {
        const choice = current;
        current = null;
        try {
          const first = await port.organizePlan({
            expectedSessionId: choice.sessionId,
            folderIds: choice.folderIds,
            destinationId: choice.destinationId,
            allTogether: choice.allTogether,
          });
          if (mounted.current && choice.generation === planGeneration.current && waitingChoice.current === null) {
            setPlan(first);
            setRows(first.rows);
            initTicks(first.rows, true);
            setPlanState("ready");
            if (first.nextCursor === null) {
              setPlanComplete(true);
            } else {
              void loadPages(first, choice.generation, choice.sessionId);
            }
          }
        } catch (error) {
          if (mounted.current && choice.generation === planGeneration.current && waitingChoice.current === null) {
            setPlanComplete(false);
            setPlanState("error");
            setDialogError(isRefusedInputError(error) ? text.destinationInvalid : text.planFailed);
          }
        }
        if (mounted.current && waitingChoice.current !== null) {
          current = waitingChoice.current;
          waitingChoice.current = null;
        }
      }
    } finally {
      planInFlight.current = false;
    }
  }, [port, initTicks, loadPages]);

  const requestPlan = useCallback((folderList: readonly OrganizeFolder[], dest: OrganizeDestination, together: boolean) => {
    const generation = ++planGeneration.current;
    const choice: PlanChoice = {
      generation,
      sessionId: sessionIdRef.current,
      folderIds: folderList.map((folder) => folder.id),
      destinationId: dest.id,
      allTogether: together,
    };
    setPlanState("loading");
    setPlanComplete(false);
    setDialogError("");
    if (planInFlight.current) {
      waitingChoice.current = choice;
      return;
    }
    void drainPlanQueue(choice);
  }, [drainPlanQueue]);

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
        const page = await optionsRef.current.listDirectory({
          parentId: folder.id,
          expectedSessionId: sessionId,
          localOnly: true,
          foldersFirst: true,
        });
        if (page.items.some((entry) => entry.kind === "file" && entry.category === "video")) return folder;
      } catch { /* an unreadable folder is not the default */ }
    }
    return folderList[0]!;
  }, [sessionId]);

  const confirmSources = useCallback(async (picked: readonly OrganizeFolder[], openDialog: () => void) => {
    if (picked.length === 0) return;
    const generation = ++planGeneration.current;
    waitingChoice.current = null;
    setSourcePickerOpen(false);
    const next = [...picked];
    setFolders(next);
    foldersRef.current = next;
    // LIB-B65: clear previous destination until the new default is resolved or user picks one.
    setDestination(null);
    destinationRef.current = null;
    setDialogError("");
    openDialog();
    setPlanState("loading");
    setPlanComplete(false);
    const folder = await defaultDestination(picked);
    if (!mounted.current || generation !== planGeneration.current) return;
    const dest = await resolveDestination(folder);
    if (!mounted.current || generation !== planGeneration.current) return;
    setDestination(dest);
    destinationRef.current = dest;
    requestPlan(picked, dest, allTogetherRef.current);
  }, [defaultDestination, resolveDestination, requestPlan]);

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
    if (foldersRef.current.length > 0) requestPlan(foldersRef.current, dest, allTogetherRef.current);
  }, [resolveDestination, requestPlan]);

  const changeAllTogether = useCallback((value: boolean) => {
    allTogetherRef.current = value;
    setAllTogether(value);
    const dest = destinationRef.current;
    if (dest && foldersRef.current.length > 0) requestPlan(foldersRef.current, dest, value);
  }, [requestPlan]);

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

  const reloadCurrentPlan = useCallback(() => {
    const dest = destinationRef.current;
    if (dest && foldersRef.current.length > 0) {
      requestPlan(foldersRef.current, dest, allTogetherRef.current);
    } else if (foldersRef.current.length > 0) {
      void confirmSources(foldersRef.current, () => undefined);
    }
  }, [confirmSources, requestPlan]);

  const groups = useMemo(() => splitOrganizeRows(rows), [rows]);
  const selectedCount = useMemo(
    () => rows.reduce((count, row) => count + (ticks.has(row.rowId) ? 1 : 0), 0),
    [rows, ticks],
  );
  const selectedRowIds = useCallback(
    () => rows.filter((row) => ticks.has(row.rowId)).map((row) => row.rowId),
    [rows, ticks],
  );

  return {
    sourcePickerOpen, setSourcePickerOpen,
    destinationPickerOpen, setDestinationPickerOpen,
    folders, foldersRef, destination, allTogether, ownFolders,
    plan, rows, groups, planState, planComplete, ticks, selectedCount, selectedRowIds,
    dialogError, setDialogError,
    confirmSources, confirmDestination, changeAllTogether, changeOwnFolders, toggleRow, reloadCurrentPlan,
    cancelPendingPlan,
  };
}
