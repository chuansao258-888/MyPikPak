import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { libraryWorkLabel, workUnread } from "../domain/workLabel";
import { newRequestId } from "../../../domain/id";
import {
  isScrapeStageEvent,
  type LibraryPort,
  type LibrarySubtitleChanged,
  type LibrarySubtitleStatus,
  type LibraryWork,
  type LibraryWriteOp,
  type ScrapeCandidate,
  type ScrapeEvent,
  type ScrapePlacement,
  type ScrapeProgress,
  type ScrapeStatus,
  type WriteProgress,
} from "../../../domain/library";
import { isOperationGoneError } from "../../../domain/portError";
import { zhCN } from "../../../locales/zh-CN";
import { BatchRunRegistry, type RunSnapshot } from "./batchRun";
import { applyWriteEvent, failedWrite, idsIn, markWritten, takeGroup, without, type Ledger, type WriteGroup } from "./ledger";
import { buildProgressRows, firstOpByFolder, lookupTotals } from "./progress";
import { applyScrapeEvent, fallbackWork, mergeResultsIntoRows, needsCheck, RowOrder, type PreviewRow } from "./rows";
import { open as openSiteCheck, readNeeded, useSiteCheck } from "./siteCheck";
import { readSkipped, writeSkipped } from "./skipped";
import type { LibraryBinding, ScrapeChip } from "./store";
import { readWorkNames } from "./workNames";
import { runWrites, type CoreAnswer, type WriteHost } from "./writeRunner";

const text = zhCN.library.scrape;
const MAX_SCRAPE_JOB_FOLDERS = 10_000;
const WORKS_PAGE_LIMIT = 96;
const RESULTS_PAGE_LIMIT = 500;
/** Long enough for the events of one moment, short enough not to be seen. */
const NAMES_WAIT_MS = 50;

const atOnce = (run: () => void) => { run(); return () => undefined; };

/** Keeps the object while its parts are the same, so that a selector sees a change only where there is one. */
function useStable<T extends object>(value: T): T {
  const last = useRef(value);
  const keys = Object.keys(value) as (keyof T)[];
  if (keys.some((key) => !Object.is(last.current[key], value[key]))) last.current = value;
  return last.current;
}

/** A state whose newest value is also known between two renders, for events and for the writes that run on. */
function useLive<T>(initial: T) {
  const [value, publish] = useState(initial);
  const live = useRef(value);
  const set = useCallback((next: (current: T) => T) => {
    live.current = next(live.current);
    const newest = live.current;
    publish(() => newest);
  }, []);
  return [value, live, set] as const;
}

const forget = (row: PreviewRow): PreviewRow => ({
  ...row, attempt: row.attempt + 1, outcome: undefined, refusedBy: undefined, retryAt: undefined, stage: undefined, detail: undefined,
  choosing: false, checked: false, refused: undefined, skipped: undefined, step: undefined,
});

export interface ScrapeBatchOptions {
  overwrite?: boolean;
  withSubtitles?: boolean;
  auto?: boolean;
}

export interface ScrapeJobOptions {
  port: LibraryPort;
  sessionId: string;
  /** D2: the list of 影库 and its reload while the page is mounted. */
  library: RefObject<LibraryBinding>;
  subtitles?: {
    checked: boolean;
    set: (checked: boolean) => void;
    autoWrite?: boolean;
    setAutoWrite?: (checked: boolean) => void;
  };
  /** When the first two reads run; the app waits for its first paint. */
  firstReads?: (run: () => void) => () => void;
  /** F7: the name of a folder from the local index. */
  folderName?: (folderId: string) => Promise<string>;
  /** D5: goes to the page that lists the look-up. */
  showResults?: (chip?: ScrapeChip) => void;
  publishNotice?: (message: string, icon: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
}

/** D1: `state` is a new object only when a part of it changed; `actions` are the closures of this render. */
// reuse-ignore: this keeps the state of the job; LibraryScrapePort is the port that it calls.
export function useScrapeJob({ port, sessionId: expectedSessionId, library, subtitles, firstReads = atOnce, folderName, showResults, publishNotice }: ScrapeJobOptions) {
  const notice = useRef(publishNotice);
  notice.current = publishNotice;
  const writeClicks = useRef<Array<Set<string>>>([]);
  const subtitleRun = useRef(new Map<string, LibrarySubtitleStatus["state"]>());
  const subtitleNoticeQueued = useRef(false);
  const session = { expectedSessionId };
  const site = useSiteCheck(expectedSessionId);
  const siteCheck = site.state;
  const siteCheckNeeded = site.needed;
  /** LIB-B76 / D3b: the work whose panel is open. */
  const [single, setSingle] = useState<string | null>(null);
  const [rows, rowsRef, setRows] = useLive<PreviewRow[]>([]);
  const [ops, opsRef, setOps] = useLive<LibraryWriteOp[]>([]);
  /** D3: the works handed to the writes. */
  const [writes, writesRef, setWrites] = useLive<Ledger>(new Map());
  /** The works of the running batch of writes, for its progress. */
  const [batch, setBatch] = useState<ReadonlySet<string>>(new Set());
  /** LIB-B71: works of the look-up that went to the writes. */
  const [taken, takenRef, setTaken] = useLive<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState(false);
  /** R5-8: the write that is being retried. */
  const [retrying, setRetrying] = useState<string | null>(null);
  const [loadingList, setLoadingList] = useState(false);
  /** D3b: look-ups that the core has not answered yet. */
  const [starting, startingRef, setStarting] = useLive(0);
  const [error, setError] = useState("");
  const [overwrite, setOverwrite] = useState(false);
  const [activeJobId, setActiveJobId] = useState<string | null>(null);
  const [serverStatus, statusRef, setServerStatus] = useLive<ScrapeStatus | null>(null);
  const [hydratedPartial, partialRef, setPartial] = useLive(false);
  /** SCRX R13: when the page persists the choice it passes prefs; tests get a
   *  local default of checked. */
  const [localSubtitles, setLocalSubtitles] = useState(true);
  const [localAutoWrite, setLocalAutoWrite] = useState(false);
  const withSubtitles = subtitles ? subtitles.checked : localSubtitles;
  const setWithSubtitles = subtitles ? subtitles.set : setLocalSubtitles;
  const autoWrite = subtitles?.autoWrite !== undefined ? subtitles.autoWrite : localAutoWrite;
  const setAutoWrite = subtitles?.setAutoWrite ?? setLocalAutoWrite;
  /** SCRX R14: the background subtitle job state per folder. */
  const [subtitleStates, subtitleStatesRef, setSubtitleStates] = useLive<Record<string, LibrarySubtitleStatus>>({});
  /** LC-96: when a folder got its last event or order; an answer that was asked for before it is old. */
  const subtitleNews = useRef({ clock: 0, at: new Map<string, number>() });
  const noteSubtitle = (folderId: string) => { subtitleNews.current.at.set(folderId, ++subtitleNews.current.clock); };
  /** F7: names of works that have no row, or a row without a name. */
  const [names, namesRef, setNames] = useLive<ReadonlyMap<string, LibraryWork>>(new Map());
  const job = useRef<string | null>(null);
  const early = useRef<ScrapeEvent[] | null>(null);
  const generation = useRef(0);
  const action = useRef<string | null>(null);
  const ready = useRef<Promise<void>>(Promise.resolve());
  const pending = useRef<Promise<void>>(Promise.resolve());
  const listVersion = useRef(0);
  const alive = useRef(true);
  /** The running writes; undefined while none is sent. */
  const running = useRef<Promise<void> | undefined>(undefined);
  /** SCT-4 d: groups whose end the core has not told yet. */
  const unknown = useRef<WriteGroup[]>([]);
  /** Finished writes: a list that was read before their end does not bring them back. */
  const finished = useRef(new Set<string>());
  /** The work of each write; the core may move a loose video into a folder of its own meanwhile. */
  const workOfOp = useRef(new Map<string, string>());
  const retried = useRef(new Set<string>());
  /** The look-up whose results were read from the core. */
  const resultsOf = useRef<string | null>(null);
  /** The page 刮削 or the ball was shown: from now on results and names are read as soon as there are any. */
  const wanted = useRef(false);
  const skippedRef = useRef(new Set<string>());
  /** Works this window asked for: they stand before the ones it only heard of. */
  const startedHere = useRef(new Set<string>());
  const askedNames = useRef(new Set<string>());
  const namesTimer = useRef<number | undefined>(undefined);
  const namesInFlight = useRef(new Set<string>());
  const order = useRef(new RowOrder()).current;
  const rowIndex = useRef(new Map<string, number>());
  const countedOutcomesRef = useRef<Set<string>>(new Set());
  const lookupWasRunning = useRef(false);
  const runsRef = useRef(new BatchRunRegistry());

  function putRows(next: PreviewRow[]) {
    rowIndex.current = new Map(next.map((row, index) => [row.work.folderId, index]));
    setRows(() => next);
  }

  function patch(id: string, values: Partial<PreviewRow>) {
    setRows((items) => items.map((row) => row.work.folderId === id ? { ...row, ...values } : row));
  }

  /** The first folder that a write names is its work. */
  function workOf({ opId, folderId }: Pick<LibraryWriteOp, "opId" | "folderId">): string {
    if (!workOfOp.current.has(opId)) workOfOp.current.set(opId, folderId);
    return workOfOp.current.get(opId)!;
  }

  async function refreshOps() {
    if (unknown.current.length) await settleUnknown();
    const version = ++listVersion.current;
    try {
      const list = await port.writeOpsList(session);
      if (version !== listVersion.current) return;
      takeOps(list);
      if (wanted.current) void readNames();
      else learnNames();
    } catch {
      if (version === listVersion.current) setError(text.error);
    }
  }

  function takeOps(list: LibraryWriteOp[]) {
    const open = list.filter((op) => !finished.current.has(op.opId));
    setOps(() => open);
    // A write the core still has open is not written, whatever its commit answered.
    const reopened = open.map(workOf).filter((id) => writesRef.current.get(id)?.state === "written");
    if (reopened.length) setWrites((ledger) => without(ledger, reopened));
  }

  function unnamed() {
    const ids = [
      ...opsRef.current.map((op) => op.folderId),
      ...[...rowsRef.current, ...[...writesRef.current.values()].map((entry) => entry.row)].filter((row) => !row.work.rootId).map((row) => row.work.folderId),
    ];
    return new Set(ids.filter((id) => !namesRef.current.has(id)));
  }

  /** Takes the missing names from the given works; without them from the list 影库 has now. */
  function learnNames(from: readonly LibraryWork[] = library.current.works) {
    const missing = unnamed();
    if (!missing.size) return;
    const found = from.filter((work) => missing.has(work.folderId));
    if (found.length) keepNames(found);
  }

  function keepNames(found: readonly LibraryWork[]) {
    setNames((current) => {
      const next = new Map(current);
      for (const work of found) next.set(work.folderId, work);
      return next;
    });
    const named = (row: PreviewRow) => row.work.rootId ? row : { ...row, work: namesRef.current.get(row.work.folderId) ?? row.work };
    if (rowsRef.current.some((row) => !row.work.rootId)) setRows((items) => items.map(named));
    if ([...writesRef.current.values()].some((entry) => !entry.row.work.rootId)) {
      setWrites((ledger) => new Map([...ledger].map(([id, entry]) => [id, { ...entry, row: named(entry.row) }])));
    }
  }

  async function readNames() {
    learnNames();
    const missing = [...unnamed()].filter((id) => !namesInFlight.current.has(id));
    if (!missing.length || typeof port.workDetails !== "function") return;
    for (const id of missing) namesInFlight.current.add(id);
    const found = await readWorkNames(port, expectedSessionId, missing).catch(() => []);
    for (const id of missing) namesInFlight.current.delete(id);
    if (!alive.current) return;
    // A work without an answer is unnamed from now on, and may still take the name of its folder.
    const known = new Map(found.map((work) => [work.folderId, work]));
    learnNames(missing.map((id) => known.get(id) ?? rowsRef.current[rowIndex.current.get(id) ?? -1]?.work ?? fallbackWork(id)));
  }

  /** Works that this window only hears of come one by one; their names are read together. */
  function readNamesSoon() {
    if (!wanted.current || namesTimer.current !== undefined) return;
    namesTimer.current = window.setTimeout(() => {
      namesTimer.current = undefined;
      void readNames();
    }, NAMES_WAIT_MS);
  }

  /** PR-9: a work without number and title takes the name of its folder; asked once, for the works on the screen. */
  function nameVisible(folderIds: string[]) {
    if (!folderName) return;
    for (const id of folderIds) {
      const work = namesRef.current.get(id) ?? rowsRef.current[rowIndex.current.get(id) ?? -1]?.work ?? writesRef.current.get(id)?.row.work;
      if (!work || work.title || work.code || work.manualCode || work.folderName || askedNames.current.has(id)) continue;
      // Number and title are being read; the page asks again when they are here.
      if (typeof port.workDetails === "function" && workUnread(namesRef.current, id, work)) continue;
      askedNames.current.add(id);
      void folderName(id).then((name) => {
        if (!alive.current) return;
        // Number and title may have come meanwhile.
        const named = { ...(namesRef.current.get(id) ?? work), folderName: name };
        keepNames([named]);
        setRows((items) => items.map((row) => row.work.folderId === id ? { ...row, work: { ...named, ...(row.work.rootId ? row.work : {}), folderName: name } } : row));
      }).catch(() => undefined);
    }
  }

  function saveSkipped() {
    if (job.current) writeSkipped(expectedSessionId, job.current, skippedRef.current);
  }

  function adoptJob(jobId: string) {
    if (job.current !== jobId) for (const id of readSkipped(expectedSessionId, jobId)) skippedRef.current.add(id);
    job.current = jobId;
    setActiveJobId(jobId);
  }

  const withSkipped = (row: PreviewRow): PreviewRow =>
    skippedRef.current.has(row.work.folderId) && !row.skipped ? { ...row, skipped: true } : row;

  /** SCT-3 a: 不写入 keeps the row and its look-up. */
  function setSkipped(folderId: string, skipped: boolean) {
    if (skipped) skippedRef.current.add(folderId);
    else skippedRef.current.delete(folderId);
    patch(folderId, { skipped: skipped || undefined });
    saveSkipped();
  }

  function receive(event: ScrapeEvent) {
    if (event.sessionId !== expectedSessionId) return;
    // Fast sources may finish before the preview invoke resolves.
    if (early.current) {
      early.current.push(event);
      return;
    }
    if (event.jobId !== job.current) return;
    if (takenRef.current.has(event.folderId)) return;

    const listed = rowsRef.current.length;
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
      if (!partialRef.current) return items;
      const work = library.current.works.find((item) => item.folderId === event.folderId) ?? fallbackWork(event.folderId, event);
      const base = withSkipped({ work, attempt: event.attempt ?? 1, checked: false });
      rowIndex.current.set(event.folderId, items.length);
      order.back([event.folderId]);
      return [...items, applyScrapeEvent(base, event)];
    });
    if (rowsRef.current.length > listed) readNamesSoon();

    if (partialRef.current && !isScrapeStageEvent(event) && !countedOutcomesRef.current.has(event.folderId)) {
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

  function receiveSubtitle(event: LibrarySubtitleChanged) {
    if (event.sessionId !== expectedSessionId) return;
    const old = subtitleStatesRef.current[event.status.folderId];
    noteSubtitle(event.status.folderId);
    setSubtitleStates((current) => ({ ...current, [event.status.folderId]: event.status }));
    const { folderId, state } = event.status;
    if (state === "pending" || state === "running" || old?.state !== state) subtitleRun.current.set(folderId, state);
    if (!subtitleNoticeQueued.current) {
      subtitleNoticeQueued.current = true;
      queueMicrotask(() => {
        subtitleNoticeQueued.current = false;
        if (!alive.current || Object.values(subtitleStatesRef.current).some((item) => item.state === "pending" || item.state === "running")) return;
        const states = [...subtitleRun.current.values()];
        subtitleRun.current.clear();
        const found = states.filter((item) => item === "done").length;
        const none = states.filter((item) => item === "none").length;
        const failed = states.filter((item) => item === "failed").length;
        if (failed) notice.current?.(text.subtitleNoticeFailed(found, failed), "alert");
        else if (found || none) notice.current?.(text.subtitleNotice(found, none), "check");
      });
    }
    if (event.status.state === "done") library.current.refreshWork?.(event.status.folderId);
  }

  /** R-LIB3: write progress owns `ops` for the whole job, including after commit
   *  returned (the panel is already collapsed then). `done` leaves the table.
   *  LIB-R1-3: the op keeps its real failing step (e.g. `upload`) instead of
   *  collapsing it to `failed`, so the reason can tell a cloud-write rejection
   *  from a scrape/code error. */
  function applyWriteProgress(event: WriteProgress) {
    if (finished.current.has(event.opId)) return;
    const folderId = workOf(event);
    if (event.step === "done") {
      finishOp(event.opId, folderId);
      return;
    }
    setWrites((ledger) => applyWriteEvent(ledger, { ...event, folderId }));
    setOps((list) => {
      const entry: LibraryWriteOp = { opId: event.opId, folderId: event.folderId, step: event.step, error: event.error ?? null };
      const index = list.findIndex((op) => op.opId === event.opId);
      if (index < 0) return [...list, entry];
      const next = [...list];
      next[index] = entry;
      return next;
    });
  }

  function finishOp(opId: string, folderId: string) {
    finished.current.add(opId);
    setOps((list) => list.some((op) => op.opId === opId) ? list.filter((op) => op.opId !== opId) : list);
    if (writesRef.current.has(folderId)) setWrites((ledger) => markWritten(ledger, [folderId]));
    else if (retried.current.delete(opId)) enterWritten(folderId);
  }

  /** D3: an unfinished write that was retried ends as a written work, also after a restart. */
  function enterWritten(folderId: string) {
    const known = rowsRef.current[rowIndex.current.get(folderId) ?? -1];
    const listed = known?.work.folderId === folderId ? known : rowsRef.current.find((row) => row.work.folderId === folderId);
    // The work is being looked up again: that look-up goes on.
    if (listed && !listed.outcome) return;
    const work = listed?.work ?? namesRef.current.get(folderId) ?? library.current.works.find((item) => item.folderId === folderId) ?? fallbackWork(folderId);
    if (listed) {
      setTaken((ids) => new Set(ids).add(folderId));
      putRows(rowsRef.current.filter((row) => row !== listed));
    }
    setWrites((ledger) => new Map(ledger).set(folderId, { state: "written", row: { attempt: 1, checked: false, ...listed, work, step: "done" } }));
  }

  function clearJobLocally() {
    generation.current++;
    early.current = null;
    const previousJobId = job.current;
    runsRef.current.clearJob(previousJobId);
    job.current = null;
    setTaken(() => new Set());
    countedOutcomesRef.current.clear();
    setActiveJobId(null);
    setServerStatus(() => null);
    setPartial(() => false);
    setLoadingList(false);
    setStarting(() => 0);
    skippedRef.current.clear();
    startedHere.current.clear();
    putRows([]);
    return previousJobId;
  }

  /** As in the core: a look-up whose works are all written has ended. */
  function endJobWhenEmpty() {
    // A look-up that still reads its list joins this job.
    if (startingRef.current || !job.current || rowsRef.current.length || idsIn(writesRef.current, "waiting", "writing").length) return;
    if (partialRef.current && (resultsOf.current !== job.current || (statusRef.current?.waiting ?? 0) > 0)) return;
    if (runsRef.current.hasRuns()) emitRunNotices();
    clearJobLocally();
  }

  /** LIB-B33: closing the panel hides it without cancelling the background job. */
  function closePanel() {
    setSingle(null);
  }

  /** LIB-B33 / UX-01: stopping drops the job in the same frame and rolls back
   *  with an in-page error if the backend refuses to cancel; false says so. */
  function stopPreview(): Promise<boolean> {
    // D3: a stop never revives or loses a write.
    if (idsIn(writesRef.current, "waiting", "writing").length) return Promise.resolve(true);
    const previousJobId = job.current;
    setSingle(null);
    if (!previousJobId) {
      clearJobLocally();
      return Promise.resolve(true);
    }
    const snapshot = {
      rows: rowsRef.current,
      serverStatus: statusRef.current,
      hydratedPartial: partialRef.current,
      taken: takenRef.current,
      counted: new Set(countedOutcomesRef.current),
      skipped: new Set(skippedRef.current),
      started: new Set(startedHere.current),
    };
    clearJobLocally();
    const cancelGen = generation.current;
    setError("");
    const request = port.scrapeCancel({ ...session, jobId: previousJobId }).then(() => true, () => {
      const refused = generation.current === cancelGen;
      if (refused) {
        countedOutcomesRef.current = snapshot.counted;
        skippedRef.current = snapshot.skipped;
        startedHere.current = snapshot.started;
        adoptJob(previousJobId);
        setTaken(() => snapshot.taken);
        putRows(snapshot.rows);
        setServerStatus(() => snapshot.serverStatus);
        setPartial(() => snapshot.hydratedPartial);
        setError(text.error);
        resultsOf.current = null;
        void syncResults(previousJobId);
      }
      return !refused;
    });
    pending.current = pending.current.then(async () => { await request; });
    return request;
  }

  async function readAllResults(jobId: string, goesOn: () => boolean) {
    const fetched: ScrapeProgress[] = [];
    let cursor: string | null = null;
    do {
      const page = await port.scrapeResults({ ...session, jobId, cursor, limit: RESULTS_PAGE_LIMIT });
      if (!goesOn()) return null;
      fetched.push(...page.rows);
      cursor = page.nextCursor;
    } while (cursor);
    return fetched;
  }

  /** LIB-B33: reopen the panel and hydrate every completed result from the
   *  service via `library_scrape_results`. */
  async function syncResults(jobId: string) {
    const token = generation.current;
    const current = () => alive.current && token === generation.current && job.current === jobId;
    try {
      if (typeof port.scrapeStatus === "function") {
        try {
          const status = await port.scrapeStatus({ ...session, jobId });
          if (!current()) return;
          setServerStatus(() => status);
        } catch {
          // Proceed to fetch results even if status fails transiently.
        }
      }
      if (typeof port.scrapeResults !== "function") return;
      const fetched = await readAllResults(jobId, current);
      if (!fetched) return;
      for (const item of fetched) countedOutcomesRef.current.add(item.folderId);
      const merged = mergeResultsIntoRows(rowsRef.current, fetched, library.current.works, takenRef.current).map(withSkipped);
      const fetchedRank = new Map(fetched.map((item, index) => [item.folderId, index]));
      merged.sort((a, b) => {
        const rank = (row: PreviewRow) => startedHere.current.has(row.work.folderId) ? -1 : (fetchedRank.get(row.work.folderId) ?? fetched.length);
        return rank(a) - rank(b);
      });
      order.back(merged.map((row) => row.work.folderId));
      putRows(merged);
      setPartial(() => true);
      resultsOf.current = jobId;
    } catch (raw) {
      if (!current()) return;
      if (!isOperationGoneError(raw)) setError(text.error);
      // LC-102: a write that took the last result ends the look-up; the rows of the write stay.
      else if (idsIn(writesRef.current, "waiting", "writing").length) resultsOf.current = jobId;
      else clearJobLocally();
    }
  }

  /** SCT-8: called when the list is shown; reads the results of a look-up once. */
  async function loadResults() {
    wanted.current = true;
    const jobId = job.current;
    if (jobId && resultsOf.current !== jobId) await syncResults(jobId);
    await readNames();
  }

  /** UX-01: the page opens in the same frame; the results come from the core meanwhile. */
  function openResults(chip?: ScrapeChip) {
    showResults?.(chip);
    setError("");
    return loadResults();
  }

  useEffect(() => {
    let disposed = false;
    alive.current = true;
    void readNeeded(port, expectedSessionId);
    const removers: Array<() => void> = [];
    function register(remove: () => void) {
      if (disposed) remove();
      else removers.push(remove);
    }
    function registerSubtitleRemover(result: unknown) {
      if (typeof result === "function") register(result as () => void);
      else if (result && typeof (result as PromiseLike<unknown>).then === "function") {
        void Promise.resolve(result).then((remove) => {
          if (typeof remove === "function") register(remove as () => void);
        }).catch(() => undefined);
      }
    }
    registerSubtitleRemover(port.onSubtitleChanged?.((event) => {
      if (!disposed) receiveSubtitle(event);
    }));
    ready.current = Promise.all([
      port.onScrapeProgress((event) => { if (!disposed) receive(event); }).then(register),
      port.onWriteProgress((event) => {
        if (!disposed && event.sessionId === expectedSessionId) applyWriteProgress(event);
      }).then(register),
    ]).then(() => undefined);
    void ready.current.catch(() => { if (!disposed) setError(text.error); });
    const cancelReads = firstReads(() => {
      void refreshOps();
      if (typeof port.scrapeStatus !== "function") return;
      void port.scrapeStatus({ ...session, jobId: null }).then((status) => {
        if (disposed || (job.current && job.current !== status.jobId)) return;
        // A look-up that was started before this answer may have joined one with more works.
        if (job.current && status.total <= rowsRef.current.length + takenRef.current.size) return;
        adoptJob(status.jobId);
        setServerStatus(() => status);
        setPartial(() => true);
        if (wanted.current) void loadResults();
      }).catch(() => undefined);
    });
    return () => {
      disposed = true;
      alive.current = false;
      cancelReads();
      window.clearTimeout(namesTimer.current);
      namesTimer.current = undefined;
      listVersion.current++;
      removers.forEach((remove) => remove());
      // LIB-B33: the job belongs to the service and outlives unmounting.
      action.current = null;
    };
  }, [port, expectedSessionId]);

  function startPreview(selection?: LibraryWork[], options?: ScrapeBatchOptions) {
    setSingle(selection?.length === 1 ? selection[0]!.folderId : null);
    setOverwrite(options?.overwrite ?? false);
    void refreshOps();
    return lookUp(selection, options);
  }

  function lookUp(named?: LibraryWork[], batchOptions?: ScrapeBatchOptions) {
    // A work that is being written this moment is looked up when it is written.
    const selection = named?.filter((work) => writesRef.current.get(work.folderId)?.state !== "writing");
    if (selection && !selection.length) return Promise.resolve();
    const placement: ScrapePlacement = selection ? "front" : "back";
    const token = generation.current;
    const previousJobId = job.current;
    const previousStatus = statusRef.current;
    setError("");
    setStarting((count) => count + 1);
    let addedIds: string[] = [];
    const restores = new Map<string, PreviewRow>();
    const restoredCounted: string[] = [];
    const takenBefore = new Set<string>();
    const writesBefore = new Map<string, NonNullable<ReturnType<Ledger["get"]>>>();
    const batchBefore = new Set<string>();
    let reopened = 0;
    let matchedDown = 0;
    let statusAdjusted = false;
    const namedIds = selection ? new Set(selection.map((work) => work.folderId)) : null;
    /** A work that is looked up again leaves the writes; its new result is shown. */
    const release = (folderIds: Iterable<string>) => {
      const ids = [...folderIds];
      ids.forEach((id) => startedHere.current.add(id));
      for (const id of ids) {
        if (takenRef.current.has(id)) takenBefore.add(id);
        const entry = writesRef.current.get(id);
        if (entry) writesBefore.set(id, entry);
      }
      if (writesBefore.size) setWrites((ledger) => without(ledger, ids));
      setBatch((current) => {
        const next = new Set(current);
        for (const id of ids) if (next.delete(id)) batchBefore.add(id);
        return next;
      });
      if (takenBefore.size) setTaken((current) => new Set([...current].filter((id) => !takenBefore.has(id))));
    };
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
          skippedRef.current.delete(work.folderId);
          namedRows.push(forget(existing));
        } else {
          namedRows.push(existing);
        }
      }
      saveSkipped();
      release(namedIds!);
      order.front([...namedIds!]);
      putRows([...namedRows, ...currentRows.filter((row) => !namedIds!.has(row.work.folderId))]);
      if (partialRef.current && previousStatus && reopened > 0) {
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
      if (!alive.current || token !== generation.current) return;
      let batchWorks: LibraryWork[] = [];
      let runFolderIds: string[] = [];
      if (selection) {
        batchWorks = [...selection];
        runFolderIds = batchWorks.map((work) => work.folderId);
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
            filter: { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: "unscraped", subtitle: null },
          });
          if (!alive.current || token !== generation.current) return;
          batchWorks.push(...page.works);
          next = page.nextCursor;
        } while (next && batchWorks.length < MAX_SCRAPE_JOB_FOLDERS);
        runFolderIds = batchWorks
          .map((work) => work.folderId)
          .filter((id) => {
            const state = writesRef.current.get(id)?.state;
            return state !== "waiting" && state !== "writing" && !skippedRef.current.has(id);
          });
        const known = new Set(rowsRef.current.map((row) => row.work.folderId));
        const missing = batchWorks.filter((work) => !known.has(work.folderId) && !writesRef.current.has(work.folderId));
        addedIds = missing.map((work) => work.folderId);
        if (missing.length) {
          release(addedIds);
          order.back(addedIds);
          putRows([...rowsRef.current, ...missing.map((work) => ({ work, attempt: 1, checked: false }))]);
        }
        setLoadingList(false);
        if (!missing.length) {
          if (batchOptions && job.current && runFolderIds.length) {
            const existingRun = runsRef.current.create(runFolderIds, {
              overwriteCover: Boolean(batchOptions.overwrite),
              withSubtitles: Boolean(batchOptions.withSubtitles),
              auto: Boolean(batchOptions.auto),
            });
            if (existingRun) {
              runsRef.current.attachJob(existingRun.id, job.current);
              processRuns();
            }
          }
          return;
        }
        batchWorks = missing;
      }
      if (!batchWorks.length) {
        setLoadingList(false);
        return;
      }
      const run = batchOptions
        ? runsRef.current.create(runFolderIds, {
          overwriteCover: Boolean(batchOptions.overwrite),
          withSubtitles: Boolean(batchOptions.withSubtitles),
          auto: Boolean(batchOptions.auto),
        })
        : null;
      early.current = [];
      let result;
      try {
        result = await port.scrapePreview({
          ...session,
          requestId: newRequestId(),
          folderIds: batchWorks.map((work) => work.folderId),
          placement,
        });
      } catch (err) {
        if (run) runsRef.current.discard(run.id);
        throw err;
      }
      if (!alive.current) return;
      if (token !== generation.current) {
        if (run) runsRef.current.discard(run.id);
        early.current = null;
        await port.scrapeCancel({ ...session, jobId: result.jobId }).catch(() => undefined);
        return;
      }
      const events = early.current ?? [];
      early.current = null;
      const previous = job.current;
      if (previous !== result.jobId) {
        if (previous) runsRef.current.clearJob(previous);
        countedOutcomesRef.current.clear();
        setTaken((ids) => new Set([...ids].filter((id) => ["waiting", "writing"].includes(writesRef.current.get(id)?.state ?? ""))));
        // D3: a new look-up begins with an empty ledger, except for the group that is being written.
        setWrites((ledger) => without(ledger, idsIn(ledger, "written")));
        setServerStatus(() => null);
        setPartial(() => false);
        const keep = new Set<string>(addedIds);
        if (namedIds) for (const id of namedIds) keep.add(id);
        if (previous) skippedRef.current.clear();
        // A new job counts the attempts of its rows from 1, whatever an ended job had reached.
        putRows(rowsRef.current
          .filter((row) => !previous || keep.has(row.work.folderId))
          .map((row) => row.attempt === 1 ? row : { ...row, attempt: 1 }));
      }
      if (run) runsRef.current.attachJob(run.id, result.jobId);
      adoptJob(result.jobId);
      saveSkipped();
      events.forEach(receive);
    }).catch(() => {
      if (!alive.current) return;
      if (token !== generation.current) {
        early.current = null;
        return;
      }
      const buffered = early.current ?? [];
      early.current = null;
      const addedSet = new Set(addedIds);
      putRows(rowsRef.current
        .map((row) => restores.get(row.work.folderId) ?? row)
        .filter((row) => !addedSet.has(row.work.folderId)));
      for (const row of restores.values()) if (row.skipped) skippedRef.current.add(row.work.folderId);
      saveSkipped();
      for (const id of restoredCounted) countedOutcomesRef.current.add(id);
      if (takenBefore.size) setTaken((ids) => new Set([...ids, ...takenBefore]));
      setBatch((current) => new Set([...current, ...batchBefore]));
      if (writesBefore.size) {
        setWrites((ledger) => new Map([...ledger, ...writesBefore]));
        void startWrites();
      }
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
    }).finally(() => {
      if (!alive.current || token !== generation.current) return;
      setStarting((count) => count - 1);
      endJobWhenEmpty();
    });
    return pending.current;
  }

  async function retryPreview(folderIds: string[]) {
    const jobId = job.current;
    const wanted = new Set(folderIds);
    if (!jobId || !wanted.size) return;
    const chosen = rowsRef.current.filter((row) => wanted.has(row.work.folderId));
    // SCT-4 c: the core retries only what it did not find; a refused work is looked up as a new one.
    const refused = chosen.filter((row) => row.refused !== undefined);
    if (refused.length) void lookUp(refused.map((row) => row.work));
    const snapshot = new Map(chosen.filter((row) => row.refused === undefined).map((row) => [row.work.folderId, row]));
    const targets = [...wanted].filter((id) => snapshot.has(id));
    if (!targets.length) return;
    setError("");
    const snapshotStatus = statusRef.current;
    // UX-01 / LIB-B31: bump attempt in the same frame so late events of the old attempt are dropped.
    setRows((items) => items.map((row) => snapshot.has(row.work.folderId) ? forget(row) : row));
    for (const id of targets) skippedRef.current.delete(id);
    saveSkipped();
    if (partialRef.current && snapshotStatus) {
      let reopened = 0;
      for (const id of targets) {
        if (snapshot.get(id)?.outcome) reopened += 1;
        countedOutcomesRef.current.delete(id);
      }
      setServerStatus(() => ({
        ...snapshotStatus,
        done: Math.max(0, snapshotStatus.done - reopened),
        waiting: snapshotStatus.waiting + reopened,
      }));
    }
    try {
      await port.scrapeRetry({ ...session, jobId, folderIds: targets });
    } catch {
      if (jobId === job.current) {
        setRows((items) => items.map((row) => snapshot.get(row.work.folderId) ?? row));
        for (const row of snapshot.values()) if (row.skipped) skippedRef.current.add(row.work.folderId);
        saveSkipped();
        if (snapshotStatus) setServerStatus(() => snapshotStatus);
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
        if (partialRef.current) {
          setServerStatus((prev) => prev && prev.jobId === jobId ? { ...prev, matched: prev.matched + 1 } : prev);
        }
      }
    } catch {
      if (jobId === job.current) {
        patch(folderId, {
          attempt: snapshot.attempt,
          outcome: snapshot.outcome,
          refusedBy: snapshot.refusedBy,
          retryAt: snapshot.retryAt,
          stage: snapshot.stage,
          checked: snapshot.checked,
          choosing: false,
        });
        setError(text.error);
      }
    }
  }

  const opByFolder = useMemo(() => firstOpByFolder(ops), [ops]);
  const rowById = useMemo(() => new Map(rows.map((row) => [row.work.folderId, row])), [rows]);
  /** What 写入云盘 may take: matched, chosen, not left out, not refused, without an open write. */
  const eligible = useCallback((row: PreviewRow) =>
    row.outcome?.kind === "matched" && !row.choosing && !row.step && !row.skipped && row.refused === undefined
      && !opByFolder.has(row.work.folderId), [opByFolder]);
  const writable = useMemo(() => rows.filter(eligible), [eligible, rows]);

  function refreshSubtitleStatus(folderIds: string[]) {
    if (!folderIds.length) return Promise.resolve();
    const asked = subtitleNews.current.clock;
    return port.subtitleStatus({ ...session, folderIds })
      .then((list) => setSubtitleStates((current) => {
        const next = { ...current };
        for (const item of list) if ((subtitleNews.current.at.get(item.folderId) ?? 0) <= asked) next[item.folderId] = item;
        return next;
      }))
      .catch(() => undefined);
  }

  /** SCRX R15: queue works for the background subtitle worker (menu entries). */
  function findSubtitle(folderIds: string[]) {
    if (!folderIds.length) return Promise.resolve();
    const previous = new Map(folderIds.map((folderId) => [folderId, subtitleStatesRef.current[folderId]]));
    setError("");
    folderIds.forEach(noteSubtitle);
    setSubtitleStates((current) => {
      const next = { ...current };
      for (const folderId of folderIds) {
        next[folderId] = { folderId, state: "pending", source: null, lang: null, error: null };
      }
      return next;
    });
    return port.subtitleEnqueue({ ...session, folderIds })
      .catch(() => {
        setSubtitleStates((current) => {
          const next = { ...current };
          for (const folderId of folderIds) {
            if (next[folderId]?.state !== "pending") continue;
            const old = previous.get(folderId);
            if (old) next[folderId] = old;
            else delete next[folderId];
          }
          return next;
        });
        setError(text.error);
      });
  }

  function check(checked: boolean, folderId: string) {
    patch(folderId, { checked });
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
        await Promise.all([refreshOps(), library.current.reload().catch(() => setError(text.error))]);
        action.current = null;
        setBusy(false);
        setRetrying(null);
      }
    }
  }

  const moveMatched = (count: number) => setServerStatus((status) => status && { ...status, matched: Math.max(0, status.matched + count) });

  /** SCT-4 / D3: hands the works to the writes in the same frame and leaves the ones that may not be written. */
  function commitInternal(
    folderIds: string[],
    override?: { jobId: string; overwriteCover: boolean; withSubtitles: boolean },
    suppressWriteNotice = false,
  ) {
    const jobId = override?.jobId ?? job.current;
    const wanted = new Set(folderIds);
    const open = firstOpByFolder(opsRef.current);
    const chosen = rowsRef.current.filter((row) => wanted.has(row.work.folderId)
      && row.outcome?.kind === "matched" && !row.choosing && !row.step && !row.skipped && row.refused === undefined
      && !open.has(row.work.folderId));
    if (!jobId || !chosen.length) return Promise.resolve();
    const ids = new Set(chosen.map((row) => row.work.folderId));
    if (!suppressWriteNotice) writeClicks.current.push(ids);
    const options = override ?? { jobId, overwriteCover: overwrite, withSubtitles };
    const goesOn = idsIn(writesRef.current, "waiting", "writing").length > 0;
    setBatch((current) => new Set([...(goesOn ? current : []), ...ids]));
    setSingle((id) => id !== null && ids.has(id) ? null : id);
    keepNames(chosen.map((row) => row.work));
    putRows(rowsRef.current.filter((row) => !ids.has(row.work.folderId)));
    setTaken((current) => new Set([...current, ...ids]));
    setWrites((ledger) => new Map([
      ...without(ledger, ids), ...chosen.map((row) => [row.work.folderId, { row, state: "waiting" as const, options }] as const),
    ]));
    moveMatched(-ids.size);
    setError("");
    return startWrites();
  }

  function commitWorks(folderIds: string[]) {
    return commitInternal(folderIds);
  }

  /** The works are 可写入 again, or 无法写入 with the reason of the core, at the place they had. */
  function giveBack(folderIds: Iterable<string>, refused?: string | null) {
    const back = [...folderIds].flatMap((id) => writesRef.current.get(id) ?? []);
    if (!back.length) return;
    const ids = new Set(back.map((entry) => entry.row.work.folderId));
    if (refused !== undefined) runsRef.current.markRefused(ids);
    else runsRef.current.markGivenBack(ids);
    setBatch((current) => new Set([...current].filter((id) => !ids.has(id))));
    setWrites((ledger) => without(ledger, ids));
    setTaken((current) => new Set([...current].filter((id) => !ids.has(id))));
    putRows(order.sort([
      ...rowsRef.current.filter((row) => !ids.has(row.work.folderId)),
      ...back.map(({ row }) => ({ ...row, step: undefined, refused })),
    ]));
    moveMatched(ids.size);
  }

  const giveBackWaiting = () => giveBack(idsIn(writesRef.current, "waiting"));

  function fail() {
    setError(text.error);
  }

  function settle(group: WriteGroup, answer: CoreAnswer, refused?: string | null) {
    const left = group.folderIds.filter((id) => writesRef.current.get(id)?.state === "writing");
    const unfinished = left.filter((id) => answer.open.has(id));
    const held = left.filter((id) => !answer.open.has(id) && answer.held.has(id));
    setWrites((ledger) => markWritten(without(ledger, unfinished), left.filter((id) => !answer.open.has(id) && !answer.held.has(id))));
    takeOps(answer.ops);
    giveBack(held, refused);
    fail();
  }

  async function ask(jobId: string): Promise<CoreAnswer> {
    const [list, results] = await Promise.all([
      port.writeOpsList(session),
      readAllResults(jobId, () => alive.current).catch((raw) => {
        // The look-up ends with its last written work.
        if (isOperationGoneError(raw)) return [];
        throw raw;
      }),
    ]);
    const ops = list.filter((op) => !finished.current.has(op.opId));
    return {
      ops,
      open: new Map(ops.map((op) => [workOf(op), op])),
      held: new Set((results ?? []).filter((row) => row.outcome.kind === "matched").map((row) => row.folderId)),
    };
  }

  async function settleUnknown() {
    const groups = unknown.current;
    unknown.current = [];
    for (const group of groups) {
      const answer = await ask(group.options.jobId).catch(() => null);
      if (!alive.current) return;
      if (answer) settle(group, answer);
      else unknown.current.push(group);
    }
  }

  const host: WriteHost = {
    alive: () => alive.current,
    next() {
      const taking = takeGroup(writesRef.current);
      if (taking) setWrites(() => taking.ledger);
      return taking?.group ?? null;
    },
    commit: ({ folderIds, options: { jobId, overwriteCover, withSubtitles: subtitlesToo } }) =>
      port.scrapeCommit({ ...session, jobId, folderIds, overwriteCover, withSubtitles: subtitlesToo }),
    ask,
    onWritten(group) {
      const left = group.folderIds.filter((id) => writesRef.current.get(id)?.state === "writing");
      setWrites((ledger) => markWritten(ledger, left));
    },
    onSettled: settle,
    onUnknown(group) {
      unknown.current.push(group);
      fail();
    },
    onJobGone(group, answer) {
      const lost = idsIn(writesRef.current, "waiting", "writing").filter((id) => writesRef.current.get(id)?.options?.jobId === group.options.jobId);
      setWrites((ledger) => without(ledger, lost));
      takeOps(answer.ops);
      if (job.current === group.options.jobId) clearJobLocally();
      fail();
    },
    giveBack,
    giveBackWaiting,
  };

  /** One run at a time; works that are added meanwhile are taken by it. */
  function startWrites() {
    running.current ??= runWrites(host).then(async () => {
      running.current = undefined;
      if (!alive.current) return;
      await Promise.all([refreshOps(), library.current.reload().catch(() => undefined)]);
      if (alive.current) {
        const clicks = writeClicks.current.splice(0);
        for (const ids of clicks) {
          if ([...ids].some((id) => {
            const state = writesRef.current.get(id)?.state;
            return state === "waiting" || state === "writing";
          })) {
            writeClicks.current.push(ids);
            continue;
          }
          const written = [...ids].filter((id) => writesRef.current.get(id)?.state === "written").length;
          const failed = [...ids].filter((id) => opsRef.current.some((op) => workOf(op) === id && failedWrite(op))).length;
          if (failed) notice.current?.(text.writeNoticeFailed(written, failed), "alert");
          else if (written) notice.current?.(text.writeNotice(written), "check");
        }
        endJobWhenEmpty();
      }
    });
    return running.current;
  }

  /** SCT-4 b: the running group ends; the works that still wait are 可写入 again. */
  function stopWriting() {
    runsRef.current.disableAuto();
    giveBackWaiting();
    if (!running.current) void refreshOps();
  }

  function retryOps(id: string, targets: LibraryWriteOp[]) {
    const answered: LibraryWriteOp[] = [];
    return perform(id, async () => {
      for (const op of targets) {
        if (!alive.current) break;
        setRetrying(op.opId);
        retried.current.add(op.opId);
        await port.writeRetry({ ...session, opId: op.opId });
        answered.push(op);
      }
    }).then(() => {
      // The list was read again: a retried write that is no longer in it is done, also without an event.
      const open = new Set(opsRef.current.map((op) => op.opId));
      for (const op of answered) if (!open.has(op.opId) && !finished.current.has(op.opId)) finishOp(op.opId, workOf(op));
    });
  }

  function retryOp(opId: string) {
    return retryOps(opId, opsRef.current.filter((op) => op.opId === opId));
  }

  /** H0-L01: the whole remaining batch at once. */
  function retryAllOps() {
    return unfinished.length ? retryOps("retry-all", unfinished) : Promise.resolve();
  }

  function discardOps(id: string, targets: LibraryWriteOp[]) {
    return perform(id, async () => {
      const previous = opsRef.current;
      const ids = new Set(targets.map((op) => op.opId));
      setOps((list) => list.filter((op) => !ids.has(op.opId)));
      try {
        for (const opId of ids) {
          if (!alive.current) break;
          await port.writeDiscard({ ...session, opId });
        }
      } catch (err) {
        setOps(() => previous);
        throw err;
      }
    });
  }

  function discardOp(opId: string) {
    return discardOps(opId, opsRef.current.filter((op) => op.opId === opId));
  }

  function discardAllOps() {
    return unfinished.length ? discardOps("discard-all", unfinished) : Promise.resolve();
  }

  /** LIB-B75: a write of the running batch is not an unfinished one until it fails. */
  const isWriting = useCallback((op: LibraryWriteOp) => {
    const entry = writes.get(workOf(op));
    return entry !== undefined && entry.state !== "written" && !failedWrite(op);
  }, [writes]);
  const unfinished = useMemo(() => ops.filter((op) => !isWriting(op)), [isWriting, ops]);

  // LIB2-3 / LIB-B33: lookup summary + write-op progress driven by events and service state.
  const {
    committedOnly, rowFailed, total: lookupTotal, done: lookupDone, waiting: lookupWaiting, matched: lookupMatched, dropCount: lookupDropCount,
  } = useMemo(() => lookupTotals(rows, rowById, taken, hydratedPartial ? serverStatus : null), [hydratedPartial, rowById, rows, serverStatus, taken]);

  const lookupVisible = Boolean(activeJobId) || starting > 0;
  const lookupRunning = lookupWaiting > 0 || loadingList || starting > 0;
  useEffect(() => {
    if (lookupWasRunning.current && !lookupRunning) void readNeeded(port, expectedSessionId);
    lookupWasRunning.current = lookupRunning;
  }, [lookupRunning, port, expectedSessionId]);

  const batchTotal = batch.size;
  const batchDone = useMemo(() => [...batch].filter((id) => (writes.get(id)?.state ?? "written") === "written").length, [batch, writes]);
  const { progressRows, progressHidden } = useMemo(() => buildProgressRows(batch, writes, opByFolder,
    (folderId) => libraryWorkLabel(names.get(folderId) ?? rowById.get(folderId)?.work ?? writes.get(folderId)?.row.work)), [batch, names, opByFolder, rowById, writes]);

  const lookup = useStable({
    visible: lookupVisible,
    running: lookupRunning,
    total: lookupTotal,
    done: lookupDone,
    matched: lookupMatched,
    waiting: lookupWaiting,
    failed: rowFailed,
    /** LIB-B71: the works whose results still wait, without the written ones. */
    remaining: Math.max(0, lookupTotal - committedOnly),
    dropCount: lookupDropCount,
  });
  const writeProgress = useStable({ running: batchDone < batchTotal, done: batchDone, total: batchTotal });

  function runSnapshot(): RunSnapshot {
    const open = firstOpByFolder(opsRef.current);
    const eligibleNow = (row: PreviewRow) =>
      row.outcome?.kind === "matched" && !row.choosing && !row.step && !row.skipped && row.refused === undefined
        && !open.has(row.work.folderId);
    return {
      rowsById: new Map(rowsRef.current.map((row) => [row.work.folderId, row])),
      writes: writesRef.current,
      opByFolder: open,
      eligible: eligibleNow,
    };
  }

  function emitRunNotices(snapshot = runSnapshot()) {
    const readyNotices = runsRef.current.collectNotices(snapshot);
    for (const item of readyNotices) {
      notice.current?.(
        text.runNotice(item.counts),
        // An alert has no button: the way to a choice goes first.
        item.counts.writeFailed > 0 && !item.chip ? "alert" : "check",
        {
          label: item.chip ? text.goChoose : text.view,
          onClick: () => void openResults(item.chip),
        },
      );
    }
  }

  function processRuns() {
    if (!alive.current || !runsRef.current.hasRuns()) return;
    const autoGroups = runsRef.current.collectAutoCommits(rowsRef.current, runSnapshot());
    for (const group of autoGroups) {
      void commitInternal(group.folderIds, {
        jobId: group.jobId,
        overwriteCover: group.overwriteCover,
        withSubtitles: group.withSubtitles,
      }, group.suppressWriteNotice);
    }
    if (autoGroups.length) return;
    emitRunNotices();
  }

  useEffect(() => {
    processRuns();
  }, [rows, writes, ops, activeJobId]);

  const state = useStable({
    ready: true,
    sessionId: expectedSessionId as string | null,
    libraryPort: port as LibraryPort | undefined,
    /** The look-up of the core, null without one. */
    jobId: activeJobId,
    open: single !== null, single, rows, names, busy, retrying, loadingList, error, overwrite, withSubtitles, autoWrite, eligible,
    writable, writes, unfinished, subtitleStates, lookup, writeProgress, progressRows, progressHidden, siteCheck, siteCheckNeeded,
  });
  const actions = {
    startPreview, retryPreview, chooseCandidate, closePanel, loadResults, openResults, stopPreview,
    commitWorks, stopWriting, leaveOut: (folderId: string) => setSkipped(folderId, true), restore: (folderId: string) => setSkipped(folderId, false),
    retryOp, discardOp, retryAllOps, discardAllOps, refreshOps,
    findSubtitle, refreshSubtitleStatus, check, setOverwrite, setWithSubtitles, setAutoWrite, learnNames, nameVisible,
    openSiteCheck: () => {
      void openSiteCheck(port, { ...session, waiting: () => rowsRef.current.filter(needsCheck).map((row) => row.work.folderId) }, retryPreview);
    },
  };
  return { state, actions };
}
export type ScrapeJobState = ReturnType<typeof useScrapeJob>["state"];
export type ScrapeJobActions = ReturnType<typeof useScrapeJob>["actions"];
/** State and actions together, for the components that show the whole job. */
export type ScrapeJob = ScrapeJobState & ScrapeJobActions;
