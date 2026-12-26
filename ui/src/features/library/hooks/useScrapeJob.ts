import { useEffect, useRef, useState } from "react";
import { libraryWorkLabel } from "../domain/workLabel";
import { newRequestId } from "../../../domain/id";
import {
  isScrapeStageEvent,
  type LibraryPort,
  type LibrarySubtitleStatus,
  type LibraryWork,
  type LibraryWriteOp,
  type ScrapeCandidate,
  type ScrapeDetail,
  type ScrapeEvent,
  type ScrapeOutcome,
  type ScrapePlacement,
  type ScrapeProgress,
  type ScrapeSource,
  type ScrapeStage,
  type ScrapeStatus,
  type WriteProgress,
} from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.scrape;
const MAX_SCRAPE_JOB_FOLDERS = 10_000;
const WORKS_PAGE_LIMIT = 96;
const RESULTS_PAGE_LIMIT = 500;
const MAX_PROGRESS_ROWS = 50;

export interface PreviewRow {
  work: LibraryWork;
  /** LIB-B31: attempt number of this row (starts at 1; incremented by retry/choose). */
  attempt: number;
  /** LIB-B29: first usable detail from a stage event for the current attempt. */
  detail?: ScrapeDetail | null;
  outcome?: ScrapeOutcome;
  refusedBy?: ScrapeSource | null;
  checked: boolean;
  choosing?: boolean;
  step?: LibraryWriteOp["step"];
  stage?: ScrapeStage;
}

export type ProgressState = "queued" | "fetching" | "writing" | "done" | "failed";
export interface ProgressRow {
  folderId: string;
  title: string;
  state: ProgressState;
  /** A write op behind the row; failed write rows offer 重试 / 放弃. */
  opId?: string;
  /** A preview row that failed before any write op existed; retry restarts its preview. */
  previewRetry?: boolean;
}

/** LIB-B29/LIB-B31: pure per-row event transition. Events of an older attempt
 *  and events arriving after an outcome for the same attempt are dropped. */
export function applyScrapeEvent(row: PreviewRow, event: ScrapeEvent): PreviewRow {
  const attempt = event.attempt ?? row.attempt;
  if (attempt < row.attempt) return row;
  const newer = attempt > row.attempt;
  if (!newer && row.outcome) return row;

  if (isScrapeStageEvent(event)) {
    if (!newer && row.stage === "cover" && event.stage === "metadata") return row;
    const detail = event.detail ?? (newer ? null : row.detail);
    return {
      ...row,
      attempt,
      stage: event.stage,
      detail,
      ...(newer ? { outcome: undefined, refusedBy: undefined, checked: false, choosing: false } : {}),
    };
  }

  return {
    ...row,
    attempt,
    outcome: event.outcome,
    refusedBy: event.refusedBy,
    stage: undefined,
    choosing: false,
    checked: event.outcome.kind === "matched",
    ...(newer ? { detail: undefined } : {}),
  };
}

// reuse-ignore: partial LibraryWork for a background stage event of a folder the current page list no longer carries
function fallbackWork(folderId: string, event?: ScrapeEvent): LibraryWork {
  const detail = event && isScrapeStageEvent(event) ? event.detail : null;
  return {
    folderId,
    rootId: "",
    state: "unscraped",
    visible: true,
    code: detail?.code || null,
    manualCode: null,
    title: detail?.title || null,
    folderName: null,
    releaseDate: detail?.releaseDate || null,
    discoveredAtMs: 0,
    hasSubtitle: false,
    subtitleCount: 0,
  };
}

function mergeResultsIntoRows(
  current: PreviewRow[],
  fetched: ScrapeProgress[],
  knownWorks: LibraryWork[],
  committed: ReadonlySet<string>,
): PreviewRow[] {
  if (!fetched.length) return current;
  const next = [...current];
  const indexById = new Map(next.map((row, index) => [row.work.folderId, index]));
  const workById = new Map(knownWorks.map((work) => [work.folderId, work]));
  for (const event of fetched) {
    if (committed.has(event.folderId)) continue;
    const existingIndex = indexById.get(event.folderId);
    if (existingIndex !== undefined) {
      next[existingIndex] = applyScrapeEvent(next[existingIndex]!, event);
    } else {
      const work = workById.get(event.folderId) ?? fallbackWork(event.folderId, event);
      const base: PreviewRow = { work, attempt: event.attempt ?? 1, checked: false };
      indexById.set(event.folderId, next.length);
      next.push(applyScrapeEvent(base, event));
    }
  }
  return next;
}

/** LIB2-3/R-LIB3: 排队 before the write starts, 写回中 through every write step. */
function opState(op: LibraryWriteOp): ProgressState {
  if (op.step === "failed" || op.error) return "failed";
  if (op.step === "organize") return "queued";
  return "writing";
}

export function useScrapeJob(
  port: LibraryPort,
  expectedSessionId: string,
  reload: () => Promise<void>,
  works: LibraryWork[] = [],
  subtitles?: { checked: boolean; set: (checked: boolean) => void },
) {
  const session = { expectedSessionId };
  const [open, setOpen] = useState(false);
  /** LIB-B76: the work whose own look-up opened the panel; the panel then shows this one only. */
  const [single, setSingle] = useState<string | null>(null);
  const [rows, setRows] = useState<PreviewRow[]>([]);
  const [ops, setOps] = useState<LibraryWriteOp[]>([]);
  const [busy, setBusy] = useState(false);
  /** R5-8: the write that is being retried. */
  const [retrying, setRetrying] = useState<string | null>(null);
  const [loadingList, setLoadingList] = useState(false);
  const [error, setError] = useState("");
  const [overwrite, setOverwrite] = useState(false);
  const [activeJobId, setActiveJobId] = useState<string | null>(null);
  const [serverStatus, setServerStatus] = useState<ScrapeStatus | null>(null);
  const [hydratedPartial, setHydratedPartial] = useState(false);
  /** SCRX R13: when the page persists the choice it passes prefs; tests get a
   *  local default of checked. */
  const [localSubtitles, setLocalSubtitles] = useState(true);
  const withSubtitles = subtitles ? subtitles.checked : localSubtitles;
  const setWithSubtitles = subtitles ? subtitles.set : setLocalSubtitles;
  /** SCRX R14: the background subtitle job state per folder. */
  const [subtitleStates, setSubtitleStates] = useState<Record<string, LibrarySubtitleStatus>>({});
  /** LIB2-3/LIB2-4: the committed batch outlives the collapsed panel. `ready`
   *  turns on once the write-op table was read after the commit, so the first
   *  frames do not mistake "no op rows yet" for "every work finished". */
  const [batch, setBatch] = useState<{ folderIds: string[]; error: string; ready: boolean } | null>(null);
  const job = useRef<string | null>(null);
  const early = useRef<ScrapeEvent[] | null>(null);
  const generation = useRef(0);
  const action = useRef<string | null>(null);
  const ready = useRef<Promise<void>>(Promise.resolve());
  const pending = useRef<Promise<void>>(Promise.resolve());
  const listVersion = useRef(0);
  const worksRef = useRef(works);
  worksRef.current = works;
  const rowsRef = useRef(rows);
  rowsRef.current = rows;
  const rowIndex = useRef(new Map<string, number>());
  function indexRows(next: PreviewRow[]) {
    rowIndex.current = new Map(next.map((row, index) => [row.work.folderId, index]));
    return next;
  }
  const hydratedPartialRef = useRef(hydratedPartial);
  hydratedPartialRef.current = hydratedPartial;
  const committedRef = useRef<Set<string>>(new Set());
  const countedOutcomesRef = useRef<Set<string>>(new Set());

  function patch(id: string, values: Partial<PreviewRow>) {
    setRows((items) => items.map((row) => row.work.folderId === id ? { ...row, ...values } : row));
  }

  async function refreshOps() {
    const version = ++listVersion.current;
    try {
      const list = await port.writeOpsList(session);
      if (version === listVersion.current) setOps(list);
    } catch {
      if (version === listVersion.current) setError(text.error);
    }
  }

  function receive(event: ScrapeEvent) {
    if (event.sessionId !== expectedSessionId) return;
    // Fast sources may finish before the preview invoke resolves.
    if (early.current) {
      early.current.push(event);
      return;
    }
    if (event.jobId !== job.current) return;
    if (committedRef.current.has(event.folderId)) return;

    setRows((items) => {
      const cached = rowIndex.current.get(event.folderId);
      const index = cached !== undefined && items[cached]?.work.folderId === event.folderId
        ? cached
        : items.findIndex((row) => row.work.folderId === event.folderId);
      if (index >= 0) {
        rowIndex.current.set(event.folderId, index);
        const current = items[index]!;
        const updated = applyScrapeEvent(current, event);
        if (updated === current) return items;
        const next = [...items];
        next[index] = updated;
        return next;
      }
      if (!hydratedPartialRef.current) return items;
      const work = worksRef.current.find((item) => item.folderId === event.folderId) ?? fallbackWork(event.folderId, event);
      const base: PreviewRow = { work, attempt: event.attempt ?? 1, checked: false };
      rowIndex.current.set(event.folderId, items.length);
      return [...items, applyScrapeEvent(base, event)];
    });

    if (hydratedPartialRef.current && !isScrapeStageEvent(event) && !countedOutcomesRef.current.has(event.folderId)) {
      countedOutcomesRef.current.add(event.folderId);
      setServerStatus((prev) => {
        if (!prev || prev.jobId !== event.jobId) return prev;
        return {
          ...prev,
          done: Math.min(prev.total, prev.done + 1),
          waiting: Math.max(0, prev.waiting - 1),
          matched: prev.matched + (event.outcome.kind === "matched" ? 1 : 0),
        };
      });
    }
  }

  /** R-LIB3: write progress owns `ops` for the whole job, including after commit
   *  returned (the panel is already collapsed then). `done` leaves the table.
   *  LIB-R1-3: the op keeps its real failing step (e.g. `upload`) instead of
   *  collapsing it to `failed`, so the reason can tell a cloud-write rejection
   *  from a scrape/code error. */
  function applyWriteProgress(event: WriteProgress) {
    setOps((list) => {
      if (event.step === "done") return list.some((op) => op.opId === event.opId) ? list.filter((op) => op.opId !== event.opId) : list;
      const entry: LibraryWriteOp = { opId: event.opId, folderId: event.folderId, step: event.step, error: event.error ?? null };
      const index = list.findIndex((op) => op.opId === event.opId);
      if (index < 0) return [...list, entry];
      const next = [...list];
      next[index] = entry;
      return next;
    });
  }

  function clearJobLocally() {
    generation.current++;
    early.current = null;
    const previousJobId = job.current;
    job.current = null;
    committedRef.current.clear();
    countedOutcomesRef.current.clear();
    setActiveJobId(null);
    setServerStatus(null);
    setHydratedPartial(false);
    setLoadingList(false);
    rowIndex.current = new Map();
    setRows([]);
    return previousJobId;
  }

  /** LIB-B33: closing the panel hides it without cancelling the background job. */
  function closePanel() {
    setOpen(false);
  }

  /** LIB-B33 / UX-01: stopping drops the job in the same frame and rolls back
   *  with an in-page error if the backend refuses to cancel. */
  function stopPreview() {
    const previousJobId = job.current;
    if (!previousJobId) {
      setOpen(false);
      return Promise.resolve();
    }
    const snapshot = {
      jobId: previousJobId,
      rows,
      serverStatus,
      hydratedPartial,
      committed: new Set(committedRef.current),
      counted: new Set(countedOutcomesRef.current),
    };
    clearJobLocally();
    const cancelGen = generation.current;
    setOpen(false);
    setError("");
    const request = port.scrapeCancel({ ...session, jobId: previousJobId }).catch(() => {
      if (generation.current === cancelGen) {
        job.current = snapshot.jobId;
        committedRef.current = snapshot.committed;
        countedOutcomesRef.current = snapshot.counted;
        setActiveJobId(snapshot.jobId);
        setRows(indexRows(snapshot.rows));
        setServerStatus(snapshot.serverStatus);
        setHydratedPartial(snapshot.hydratedPartial);
        setError(text.error);
      }
    });
    pending.current = pending.current.then(() => request);
    return request;
  }

  /** LIB-B33: reopen the panel and hydrate every completed result from the
   *  service via `library_scrape_results`. */
  async function syncResults(jobId: string) {
    const token = generation.current;
    try {
      if (typeof port.scrapeStatus === "function") {
        try {
          const status = await port.scrapeStatus({ ...session, jobId });
          if (token !== generation.current || job.current !== jobId) return;
          setServerStatus(status);
        } catch {
          // Proceed to fetch results even if status fails transiently.
        }
      }
      if (typeof port.scrapeResults !== "function") return;
      const fetched: ScrapeProgress[] = [];
      let cursor: string | null = null;
      do {
        const page = await port.scrapeResults({ ...session, jobId, cursor, limit: RESULTS_PAGE_LIMIT });
        if (token !== generation.current || job.current !== jobId) return;
        fetched.push(...page.rows);
        cursor = page.nextCursor;
      } while (cursor);
      for (const item of fetched) countedOutcomesRef.current.add(item.folderId);
      setRows((items) => indexRows(mergeResultsIntoRows(items, fetched, worksRef.current, committedRef.current)));
      setHydratedPartial(true);
    } catch {
      if (token === generation.current && job.current === jobId) {
        setError(text.error);
      }
    }
  }

  function openResults() {
    const jobId = job.current;
    if (!jobId) return Promise.resolve();
    // UX-01: panel opens in the same frame; backend results hydrate in parallel.
    setSingle(null);
    setOpen(true);
    setError("");
    return syncResults(jobId);
  }

  useEffect(() => {
    let disposed = false;
    const removers: Array<() => void> = [];
    function register(remove: () => void) {
      if (disposed) remove();
      else removers.push(remove);
    }
    ready.current = Promise.all([
      port.onScrapeProgress((event) => { if (!disposed) receive(event); }).then(register),
      port.onWriteProgress((event) => {
        if (disposed || event.sessionId !== expectedSessionId) return;
        patch(event.folderId, { step: event.error ? "failed" : event.step, checked: false });
        applyWriteProgress(event);
      }).then(register),
    ]).then(() => undefined);
    void ready.current.catch(() => { if (!disposed) setError(text.error); });
    void refreshOps();
    if (typeof port.scrapeStatus === "function") {
      void port.scrapeStatus({ ...session, jobId: null }).then((status) => {
        if (disposed || job.current) return;
        job.current = status.jobId;
        setActiveJobId(status.jobId);
        setServerStatus(status);
        setHydratedPartial(true);
      }).catch(() => undefined);
    }
    return () => {
      disposed = true;
      listVersion.current++;
      removers.forEach((remove) => remove());
      // LIB-B33: the job belongs to the service and outlives unmounting.
      action.current = null;
    };
  }, [port, expectedSessionId]);

  function startPreview(selection?: LibraryWork[]) {
    if (action.current) return;
    const placement: ScrapePlacement = selection ? "front" : "back";
    const token = generation.current;
    const previousJobId = job.current;
    const previousStatus = serverStatus;
    setBatch(null);
    setSingle(selection?.length === 1 ? selection[0]!.folderId : null);
    setOpen(true);
    setError("");
    setOverwrite(false);
    void refreshOps();
    let addedIds: string[] = [];
    const restores = new Map<string, PreviewRow>();
    const restoredCounted: string[] = [];
    const writtenBefore: string[] = [];
    let reopened = 0;
    let matchedDown = 0;
    let statusAdjusted = false;
    const namedIds = selection ? new Set(selection.map((work) => work.folderId)) : null;
    if (selection) {
      const currentRows = rowsRef.current;
      const existingById = new Map(currentRows.map((row) => [row.work.folderId, row]));
      const namedRows: PreviewRow[] = [];
      for (const work of selection) {
        const existing = existingById.get(work.folderId);
        if (!existing) {
          addedIds.push(work.folderId);
          namedRows.push({ work, attempt: 1, checked: false });
        } else if (existing.outcome) {
          restores.set(work.folderId, existing);
          if (countedOutcomesRef.current.has(work.folderId)) {
            countedOutcomesRef.current.delete(work.folderId);
            restoredCounted.push(work.folderId);
          }
          reopened += 1;
          if (existing.outcome.kind === "matched") matchedDown += 1;
          namedRows.push({
            ...existing,
            attempt: existing.attempt + 1,
            outcome: undefined,
            refusedBy: undefined,
            stage: undefined,
            detail: undefined,
            choosing: false,
            checked: false,
          });
        } else {
          namedRows.push(existing);
        }
      }
      const nextRows = [...namedRows, ...currentRows.filter((row) => !namedIds!.has(row.work.folderId))];
      rowsRef.current = nextRows;
      setRows(indexRows(nextRows));
      if (hydratedPartial && previousStatus && reopened > 0) {
        statusAdjusted = true;
        setServerStatus((prev) => prev && prev.jobId === previousStatus.jobId ? {
          ...prev,
          done: Math.max(0, prev.done - reopened),
          waiting: prev.waiting + reopened,
          matched: Math.max(0, prev.matched - matchedDown),
        } : prev);
      }
    } else {
      setLoadingList(true);
    }
    pending.current = pending.current.then(async () => {
      await ready.current;
      if (token !== generation.current) return;
      let batchWorks: LibraryWork[] = [];
      if (selection) {
        batchWorks = [...selection];
      } else {
        // LIB-B33/LIB-B33b: 「刮削全部未刮削」 adds what is missing at the back.
        let next: string | null = null;
        do {
          const remainingBudget = MAX_SCRAPE_JOB_FOLDERS - batchWorks.length;
          if (remainingBudget <= 0) break;
          const page = await port.worksPage({
            ...session,
            sort: "added",
            cursor: next,
            limit: Math.min(WORKS_PAGE_LIMIT, remainingBudget),
            filter: { actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: "unscraped", subtitle: null },
          });
          if (token !== generation.current) return;
          batchWorks.push(...page.works);
          next = page.nextCursor;
        } while (next && batchWorks.length < MAX_SCRAPE_JOB_FOLDERS);
        const known = new Set(rowsRef.current.map((row) => row.work.folderId));
        const missing = batchWorks.filter((work) => !known.has(work.folderId));
        addedIds = missing.map((work) => work.folderId);
        if (missing.length) {
          const addedRows: PreviewRow[] = missing.map((work) => ({ work, attempt: 1, checked: false }));
          const nextRows = [...rowsRef.current, ...addedRows];
          rowsRef.current = nextRows;
          setRows(indexRows(nextRows));
        }
        setLoadingList(false);
        if (!missing.length) return;
        batchWorks = missing;
      }
      if (!batchWorks.length) {
        setLoadingList(false);
        return;
      }
      early.current = [];
      // A written work that is looked up again shows its new result.
      for (const work of batchWorks) if (committedRef.current.delete(work.folderId)) writtenBefore.push(work.folderId);
      const result = await port.scrapePreview({
        ...session,
        requestId: newRequestId(),
        folderIds: batchWorks.map((work) => work.folderId),
        placement,
      });
      if (token !== generation.current) {
        early.current = null;
        await port.scrapeCancel({ ...session, jobId: result.jobId }).catch(() => undefined);
        return;
      }
      const events = early.current ?? [];
      early.current = null;
      const previous = job.current;
      if (previous !== result.jobId) {
        committedRef.current.clear();
        countedOutcomesRef.current.clear();
        setServerStatus(null);
        setHydratedPartial(false);
        const keep = new Set<string>(addedIds);
        if (namedIds) for (const id of namedIds) keep.add(id);
        // A new job counts the attempts of its rows from 1, whatever an ended job had reached.
        const nextRows = rowsRef.current
          .filter((row) => !previous || keep.has(row.work.folderId))
          .map((row) => row.attempt === 1 ? row : { ...row, attempt: 1 });
        rowsRef.current = nextRows;
        setRows(indexRows(nextRows));
      }
      job.current = result.jobId;
      setActiveJobId(result.jobId);
      events.forEach(receive);
    }).catch(() => {
      if (token !== generation.current) {
        early.current = null;
        return;
      }
      const buffered = early.current ?? [];
      early.current = null;
      const addedSet = new Set(addedIds);
      setRows((items) => {
        const next = items
          .map((row) => restores.get(row.work.folderId) ?? row)
          .filter((row) => !addedSet.has(row.work.folderId));
        rowsRef.current = next;
        return indexRows(next);
      });
      for (const id of restoredCounted) countedOutcomesRef.current.add(id);
      for (const id of writtenBefore) committedRef.current.add(id);
      if (statusAdjusted && previousStatus) {
        setServerStatus((prev) => prev && prev.jobId === previousStatus.jobId ? {
          ...prev,
          done: Math.min(prev.total, prev.done + reopened),
          waiting: Math.max(0, prev.waiting - reopened),
          matched: prev.matched + matchedDown,
        } : prev);
      }
      setLoadingList(false);
      setError(text.error);
      if (job.current === previousJobId && previousJobId) buffered.forEach(receive);
    });
    return pending.current;
  }

  async function retryPreview(folderIds: string[]) {
    const jobId = job.current;
    const targets = [...new Set(folderIds)];
    if (!jobId || !targets.length || action.current) return;
    setError("");
    const targetSet = new Set(targets);
    const snapshot = new Map(rows.filter((row) => targetSet.has(row.work.folderId)).map((row) => [row.work.folderId, row]));
    const snapshotStatus = serverStatus;
    // UX-01 / LIB-B31: bump attempt in the same frame so late events of the old attempt are dropped.
    setRows((items) => items.map((row) => (targetSet.has(row.work.folderId)
      ? { ...row, attempt: row.attempt + 1, outcome: undefined, refusedBy: undefined, stage: undefined, detail: undefined, choosing: false, checked: false } : row)));
    if (hydratedPartial && serverStatus) {
      let reopened = 0;
      for (const id of targets) {
        if (snapshot.get(id)?.outcome) reopened += 1;
        countedOutcomesRef.current.delete(id);
      }
      setServerStatus({
        ...serverStatus,
        done: Math.max(0, serverStatus.done - reopened),
        waiting: serverStatus.waiting + reopened,
      });
    }
    try {
      await port.scrapeRetry({ ...session, jobId, folderIds: targets });
    } catch {
      if (jobId === job.current) {
        setRows((items) => items.map((row) => snapshot.get(row.work.folderId) ?? row));
        if (snapshotStatus) setServerStatus(snapshotStatus);
        setError(text.error);
      }
    }
  }

  async function chooseCandidate(row: PreviewRow, candidate: ScrapeCandidate) {
    const jobId = job.current;
    setError("");
    if (!jobId || row.choosing || row.outcome?.kind !== "ambiguous") return;
    const folderId = row.work.folderId;
    const snapshot = row;
    // UX-01 / LIB-B31: show the chosen match in the same frame and advance attempt.
    patch(folderId, {
      attempt: row.attempt + 1,
      outcome: { kind: "matched", value: candidate },
      refusedBy: null,
      stage: undefined,
      checked: true,
      choosing: true,
    });
    try {
      await port.scrapeChoose({ ...session, jobId, folderId, candidateId: candidate.candidateId });
      if (jobId === job.current) {
        patch(folderId, { choosing: false });
        if (hydratedPartial) {
          setServerStatus((prev) => prev && prev.jobId === jobId ? { ...prev, matched: prev.matched + 1 } : prev);
        }
      }
    } catch {
      if (jobId === job.current) {
        patch(folderId, {
          attempt: snapshot.attempt,
          outcome: snapshot.outcome,
          refusedBy: snapshot.refusedBy,
          stage: snapshot.stage,
          checked: snapshot.checked,
          choosing: false,
        });
        setError(text.error);
      }
    }
  }

  function eligible(row: PreviewRow) {
    return row.outcome?.kind === "matched" && !row.choosing && !row.step && !ops.some((op) => op.folderId === row.work.folderId);
  }
  const own = single === null ? undefined : rows.find((row) => row.work.folderId === single);
  // LIB-B76 / R5-7: the panel of one work never shows another one, also when its row is gone.
  const shown = single === null ? rows : own ? [own] : [];
  const selected = shown.filter((row) => row.checked && eligible(row));

  function refreshSubtitleStatus(folderIds: string[]) {
    if (!folderIds.length) return Promise.resolve();
    return port.subtitleStatus({ ...session, folderIds })
      .then((list) => setSubtitleStates((prev) => {
        const next = { ...prev };
        for (const item of list) next[item.folderId] = item;
        return next;
      }))
      .catch(() => undefined);
  }

  /** SCRX R15: queue works for the background subtitle worker (menu entries). */
  function findSubtitle(folderIds: string[]) {
    if (!folderIds.length) return Promise.resolve();
    return port.subtitleEnqueue({ ...session, folderIds })
      .then(() => refreshSubtitleStatus(folderIds))
      .catch(() => setError(text.error));
  }

  function check(checked: boolean, id?: string) {
    const ids = id ? [id] : single === null ? null : [single];
    setRows((items) => items.map((row) => (!ids || ids.includes(row.work.folderId)) && eligible(row) ? { ...row, checked } : row));
  }

  async function perform(id: string, operation: () => Promise<void>) {
    if (action.current) return;
    action.current = id;
    setBusy(true);
    setError("");
    try {
      await operation();
    } catch {
      if (action.current === id) setError(text.error);
    } finally {
      if (action.current === id) {
        await Promise.all([refreshOps(), reload().catch(() => setError(text.error))]);
        action.current = null;
        setBusy(false);
        setRetrying(null);
      }
    }
  }

  /** LIB2-4 / UX-01 / LIB-B33: the panel collapses in the same frame the commit
   *  is accepted; committed rows leave while remaining rows stay for later writes.
   *  Failures roll back the committed rows and surface in the header popover. */
  function commitSelected() {
    const jobId = job.current;
    if (!jobId || !selected.length || action.current) return;
    const folderIds = selected.map((row) => row.work.folderId);
    const committedSet = new Set(folderIds);
    const snapshotRows = rows;
    const snapshotStatus = serverStatus;
    const snapshotHydrated = hydratedPartial;
    const snapshotCommitted = new Set(committedRef.current);
    const remaining = rows.filter((row) => !committedSet.has(row.work.folderId));
    const finishesJob = remaining.length === 0 && (!hydratedPartial || (serverStatus?.waiting ?? 0) === 0);

    setOpen(false);
    setRows(indexRows(remaining));
    if (finishesJob) {
      committedRef.current.clear();
      job.current = null;
      setActiveJobId(null);
      setServerStatus(null);
      setHydratedPartial(false);
    } else {
      for (const id of folderIds) committedRef.current.add(id);
      if (serverStatus) {
        setServerStatus({
          ...serverStatus,
          matched: Math.max(0, serverStatus.matched - folderIds.length),
        });
      }
    }
    setError("");
    setBatch({ folderIds, error: "", ready: false });
    action.current = jobId;
    setBusy(true);
    pending.current = pending.current.then(async () => {
      try {
        await port.scrapeCommit({ ...session, jobId, folderIds, overwriteCover: overwrite, withSubtitles });
      } catch {
        if (action.current === jobId) {
          committedRef.current = snapshotCommitted;
          if (!job.current) {
            job.current = jobId;
            setActiveJobId(jobId);
            setHydratedPartial(snapshotHydrated);
          }
          setRows((current) => {
            const present = new Set(current.map((row) => row.work.folderId));
            const restored = snapshotRows.filter((row) => committedSet.has(row.work.folderId) && !present.has(row.work.folderId));
            return indexRows([...restored, ...current]);
          });
          if (snapshotStatus) setServerStatus(snapshotStatus);
          setBatch({ folderIds, error: text.error, ready: false });
          setError(text.error);
        } else {
          for (const id of folderIds) committedRef.current.delete(id);
        }
      } finally {
        if (action.current === jobId) {
          await Promise.all([refreshOps(), reload().catch(() => undefined)]);
          setBatch((current) => current ? { ...current, ready: true } : current);
          action.current = null;
          setBusy(false);
        }
      }
    });
    return pending.current;
  }

  function retryOp(opId: string) {
    return perform(opId, () => {
      setRetrying(opId);
      return port.writeRetry({ ...session, opId });
    });
  }

  function discardOp(opId: string) {
    return perform(opId, async () => {
      setOps((list) => list.filter((op) => op.opId !== opId));
      try {
        await port.writeDiscard({ ...session, opId });
      } catch (err) {
        setOps(ops);
        throw err;
      }
    });
  }

  /** H0-L01: the progress popover offers the whole remaining batch at once. */
  function retryAllOps() {
    const ids = ops.map((op) => op.opId);
    if (!ids.length) return Promise.resolve();
    return perform("retry-all", async () => {
      for (const opId of ids) {
        setRetrying(opId);
        await port.writeRetry({ ...session, opId });
      }
    });
  }

  function discardAllOps() {
    const ids = ops.map((op) => op.opId);
    const previous = ops;
    if (!ids.length) return Promise.resolve();
    return perform("discard-all", async () => {
      setOps((list) => list.filter((op) => !ids.includes(op.opId)));
      try {
        for (const opId of ids) await port.writeDiscard({ ...session, opId });
      } catch (err) {
        setOps(previous);
        throw err;
      }
    });
  }

  // LIB2-3 / LIB-B33: lookup summary + write-op progress driven by events and service state.
  const titleFor = (folderId: string) => {
    const work = works.find((item) => item.folderId === folderId)
      ?? rows.find((row) => row.work.folderId === folderId)?.work;
    return libraryWorkLabel(work);
  };

  const rowDone = rows.filter((row) => Boolean(row.outcome)).length;
  const rowMatched = rows.filter((row) => row.outcome?.kind === "matched").length;
  const rowFailed = rows.filter((row) => row.outcome?.kind === "failed").length;
  const rowActionable = rows.filter((row) => row.outcome?.kind === "matched" || row.outcome?.kind === "ambiguous").length;

  const rowIds = new Set(rows.map((row) => row.work.folderId));
  let committedOnly = 0;
  for (const id of committedRef.current) {
    if (!rowIds.has(id)) committedOnly += 1;
  }
  // LIB-B71: panel, card and header button share one total (all works of the look-up, also after partial writes).
  const localTotal = rows.length + committedOnly;
  const localDone = rowDone + committedOnly;

  const lookupTotal = hydratedPartial && serverStatus ? Math.max(serverStatus.total, localTotal) : localTotal;
  const lookupDone = hydratedPartial && serverStatus ? Math.min(lookupTotal, Math.max(serverStatus.done, localDone)) : localDone;
  const lookupWaiting = hydratedPartial && serverStatus ? Math.max(0, lookupTotal - lookupDone) : localTotal - localDone;
  const lookupMatched = hydratedPartial && serverStatus ? Math.max(serverStatus.matched, rowMatched) : rowMatched;
  const lookupDropCount = hydratedPartial && serverStatus ? Math.max(serverStatus.matched, rowActionable) : rowActionable;

  const lookupVisible = Boolean(activeJobId) || (open && rows.length > 0);
  const lookupRunning = lookupWaiting > 0 || loadingList;
  // LIB-B71/LIB-B67: the header button counts only works whose results still wait, never written ones.
  const lookupRemaining = Math.max(0, lookupTotal - committedOnly);
  const lookupLabel = open
    ? lookupWaiting > 0
      ? text.progressPreview(lookupDone, lookupTotal)
      : text.previewDone(lookupRemaining, rowFailed)
    : lookupWaiting > 0
      ? text.lookupRunning
      : text.previewDone(lookupRemaining, rowFailed);

  // LIB-B76: the title of the panel counts what the panel lists, so it agrees with the header button.
  const shownCount = single !== null
    ? { done: own?.outcome ? 1 : 0, total: shown.length }
    : { done: Math.max(0, lookupDone - committedOnly), total: lookupRemaining };

  const batchTotal = batch?.folderIds.length ?? 0;
  const batchTerminal = !batch?.ready
    ? 0
    : batch.folderIds.filter((folderId) => {
        const op = ops.find((item) => item.folderId === folderId);
        return !op || op.step === "failed" || Boolean(op.error);
      }).length;
  const batchRunning = Boolean(batch) && !batch?.error && batchTerminal < batchTotal;
  /** LIB-B75: a write of the running batch is not an unfinished one until it fails. */
  const isWriting = (op: LibraryWriteOp) =>
    batchRunning && opState(op) !== "failed" && Boolean(batch?.folderIds.includes(op.folderId));

  const allProgressRows: ProgressRow[] = [];
  const seen = new Set<string>();
  if (batch) {
    for (const folderId of batch.folderIds) {
      const op = ops.find((item) => item.folderId === folderId);
      const row = rows.find((item) => item.work.folderId === folderId);
      seen.add(folderId);
      if (op) {
        const state = opState(op);
        allProgressRows.push({ folderId, title: titleFor(folderId), state, opId: op.opId });
      } else if (row && !row.outcome) {
        allProgressRows.push({ folderId, title: titleFor(folderId), state: "fetching" });
      } else if (row?.outcome?.kind === "failed") {
        allProgressRows.push({ folderId, title: titleFor(folderId), state: "failed", previewRetry: true });
      } else {
        allProgressRows.push({ folderId, title: titleFor(folderId), state: batch.ready ? "done" : "queued" });
      }
    }
  }
  for (const op of ops) {
    if (seen.has(op.folderId)) continue;
    seen.add(op.folderId);
    const state = opState(op);
    allProgressRows.push({ folderId: op.folderId, title: titleFor(op.folderId), state, opId: op.opId });
  }
  // LIB-B33c: failed first, then those being written; at most 50 rows.
  const progressRank = (state: ProgressState) =>
    state === "failed" ? 0 : state === "writing" || state === "fetching" ? 1 : state === "queued" ? 2 : 3;
  const progressRows = allProgressRows
    .map((row, index) => ({ row, index }))
    .sort((left, right) => progressRank(left.row.state) - progressRank(right.row.state) || left.index - right.index)
    .slice(0, MAX_PROGRESS_ROWS)
    .map((entry) => entry.row);
  const progressHidden = Math.max(0, allProgressRows.length - progressRows.length);

  const progressError = batch?.error ?? "";
  const writeVisible = Boolean(progressError) || batchRunning || ops.length > 0;
  const writeLabel = batchRunning
    ? text.progressWrite(batchTerminal, batchTotal)
    : text.writeIncomplete(ops.length);
  const writeFailed = writeVisible && !batchRunning;

  const progressVisible = lookupVisible || writeVisible;
  // LIB-B67: a running look-up names the button, then a write, then results that wait.
  const namesLookup = lookupVisible && (open || lookupRunning || !writeVisible);
  const progressLabel = namesLookup ? lookupLabel : writeLabel;
  const progressFailed = !namesLookup && writeFailed;

  const lookup = {
    visible: lookupVisible,
    running: lookupRunning,
    label: lookupLabel,
    total: lookupTotal,
    done: lookupDone,
    matched: lookupMatched,
    waiting: lookupWaiting,
    failed: rowFailed,
    dropCount: lookupDropCount,
  };
  const writeProgress = {
    visible: writeVisible,
    running: batchRunning,
    failed: writeFailed,
    label: writeLabel,
  };

  return {
    open, rows, shown, shownCount, single, ops, works, busy, retrying, loadingList, error, overwrite, setOverwrite, check, eligible, selected,
    startPreview, retryPreview, chooseCandidate, closePanel, openResults, stopPreview, cancelPreview: closePanel,
    commitSelected, retryOp, discardOp, retryAllOps, discardAllOps, refreshOps,
    withSubtitles, setWithSubtitles, findSubtitle, refreshSubtitleStatus, subtitleStates,
    lookup, writeProgress, isWriting,
    progressRows, progressHidden, progressVisible, progressLabel, progressFailed, progressError,
  };
}
export type ScrapeJob = ReturnType<typeof useScrapeJob>;
