import { useEffect, useRef, useState } from "react";
import { libraryWorkLabel } from "../domain/workLabel";
import { newRequestId } from "../../../domain/id";
import type {
  LibraryPort, LibrarySubtitleStatus, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeOutcome, ScrapeProgress, ScrapeSource, WriteProgress,
} from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.scrape;
export interface PreviewRow {
  work: LibraryWork;
  outcome?: ScrapeOutcome;
  refusedBy?: ScrapeSource | null;
  checked: boolean;
  choosing?: boolean;
  step?: LibraryWriteOp["step"];
  stage?: "metadata" | "cover";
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

/** LIB2-3/R-LIB3: 排队 before the write starts, 写回中 through every write step. */
function opState(op: LibraryWriteOp): ProgressState {
  if (op.step === "failed" || op.error) return "failed";
  if (op.step === "organize") return "queued";
  return "writing";
}

export function useScrapeJob(port: LibraryPort, expectedSessionId: string, reload: () => Promise<void>, works: LibraryWork[] = [], subtitles?: { checked: boolean; set: (checked: boolean) => void }) {
  const session = { expectedSessionId };
  const [open, setOpen] = useState(false);
  const [rows, setRows] = useState<PreviewRow[]>([]);
  const [ops, setOps] = useState<LibraryWriteOp[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [overwrite, setOverwrite] = useState(false);
  const [cursor, setCursor] = useState<string | null>(null);
  /** SCRX R13: when the page persists the choice it passes prefs; tests get a
   *  local default of checked. */
  const [localSubtitles, setLocalSubtitles] = useState(true);
  const withSubtitles = subtitles ? subtitles.checked : localSubtitles;
  const setWithSubtitles = subtitles ? subtitles.set : setLocalSubtitles;
  /** SCRX R14: the background subtitle job state per folder. */
  const [subtitleStates, setSubtitleStates] = useState<Record<string, LibrarySubtitleStatus["state"]>>({});
  /** LIB2-3/LIB2-4: the committed batch outlives the collapsed panel. `ready`
   *  turns on once the write-op table was read after the commit, so the first
   *  frames do not mistake "no op rows yet" for "every work finished". */
  const [batch, setBatch] = useState<{ folderIds: string[]; error: string; ready: boolean } | null>(null);
  const job = useRef<string | null>(null);
  const early = useRef<ScrapeProgress[] | null>(null);
  const generation = useRef(0);
  const action = useRef<string | null>(null);
  const ready = useRef<Promise<void>>(Promise.resolve());
  const pending = useRef<Promise<void>>(Promise.resolve());
  const listVersion = useRef(0);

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

  function receive(event: ScrapeProgress) {
    if (event.sessionId !== expectedSessionId) return;
    const stage = (event as ScrapeProgress & { stage?: "metadata" | "cover" }).stage;
    // Fast sources may finish before the preview invoke resolves.
    if (early.current) {
      early.current.push(event);
    } else if (event.jobId === job.current) {
      if (stage) patch(event.folderId, { stage });
      else patch(event.folderId, { outcome: event.outcome, refusedBy: event.refusedBy, checked: event.outcome.kind === "matched", stage: undefined });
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

  function stop() {
    generation.current++;
    early.current = null;
    const jobId = job.current;
    job.current = null;
    if (jobId) {
      pending.current = port.scrapeCancel({ ...session, jobId }).catch(() => {
        setError(text.error);
      });
    }
  }

  function cancelPreview() {
    stop();
    setOpen(false);
    setRows([]);
    setCursor(null);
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
    return () => {
      disposed = true;
      listVersion.current++;
      removers.forEach((remove) => remove());
      stop();
      action.current = null;
    };
  }, [port, expectedSessionId]);

  function startPreview(selection?: LibraryWork[], after: string | null = null) {
    if (action.current) return;
    stop();
    const token = generation.current;
    setBatch(null);
    setOpen(true);
    setRows([]);
    setCursor(null);
    setError("");
    setOverwrite(false);
    void refreshOps();
    pending.current = pending.current.then(async () => {
      await ready.current;
      if (token !== generation.current) return;
      const batchWorks = selection ?? [];
      if (!selection) {
        let next = after;
        do {
          const page = await port.worksPage({
            ...session, sort: "added", cursor: next, limit: Math.min(96, 500 - batchWorks.length),
            filter: { actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: "unscraped", subtitle: null },
          });
          if (token !== generation.current) return;
          batchWorks.push(...page.works);
          next = page.nextCursor;
        } while (next && batchWorks.length < 500);
        setCursor(next);
      }
      if (!batchWorks.length) return;
      setRows(batchWorks.map((work) => ({ work, checked: false })));
      early.current = [];
      const result = await port.scrapePreview({
        ...session, requestId: newRequestId(), folderIds: batchWorks.map((w) => w.folderId),
      });
      if (token !== generation.current) {
        await port.scrapeCancel({ ...session, jobId: result.jobId });
        return;
      }
      job.current = result.jobId;
      const events = early.current;
      early.current = null;
      events.forEach(receive);
    }).catch(() => {
      if (token === generation.current) {
        early.current = null;
        setError(text.error);
      }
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
    setRows((items) => items.map((row) => (targetSet.has(row.work.folderId)
      ? { ...row, outcome: undefined, stage: undefined, choosing: false, checked: false } : row)));
    try {
      await port.scrapeRetry({ ...session, jobId, folderIds: targets });
    } catch {
      if (jobId === job.current) {
        setRows((items) => items.map((row) => snapshot.get(row.work.folderId) ?? row));
        setError(text.error);
      }
    }
  }

  async function chooseCandidate(row: PreviewRow, candidate: ScrapeCandidate) {
    const jobId = job.current;
    setError("");
    if (!jobId || row.choosing || row.outcome?.kind !== "ambiguous") return;
    const folderId = row.work.folderId;
    patch(folderId, { choosing: true });
    try {
      await port.scrapeChoose({ ...session, jobId, folderId, candidateId: candidate.candidateId });
      if (jobId === job.current) patch(folderId, { outcome: { kind: "matched", value: candidate }, checked: true, choosing: false });
    } catch {
      if (jobId === job.current) {
        patch(folderId, { choosing: false });
        setError(text.error);
      }
    }
  }

  function eligible(row: PreviewRow) {
    return row.outcome?.kind === "matched" && !row.step && !ops.some((op) => op.folderId === row.work.folderId);
  }
  const selected = rows.filter((row) => row.checked && eligible(row));

  function refreshSubtitleStatus(folderIds: string[]) {
    if (!folderIds.length) return Promise.resolve();
    return port.subtitleStatus({ ...session, folderIds })
      .then((list) => setSubtitleStates((prev) => {
        const next = { ...prev };
        for (const item of list) next[item.folderId] = item.state;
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
    setRows((items) => items.map((row) => (!id || id === row.work.folderId) && eligible(row) ? { ...row, checked } : row));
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
      }
    }
  }
  /** LIB2-4/UX-01: the panel collapses in the same frame the commit is accepted;
   *  failures surface in the header progress popover instead of reopening it. */
  function commitSelected() {
    const jobId = job.current;
    if (!jobId || !selected.length) return;
    const folderIds = selected.map((row) => row.work.folderId);
    setOpen(false);
    setRows([]);
    setCursor(null);
    setError("");
    setBatch({ folderIds, error: "", ready: false });
    action.current = jobId;
    setBusy(true);
    pending.current = pending.current.then(async () => {
      try {
        await port.scrapeCommit({ ...session, jobId, folderIds, overwriteCover: overwrite, withSubtitles });
      } catch {
        setBatch({ folderIds, error: text.error, ready: false });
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
    return perform(opId, () => port.writeRetry({ ...session, opId }));
  }
  function discardOp(opId: string) {
    return perform(opId, async () => {
      setOps((list) => list.filter((op) => op.opId !== opId));
      try {
        await port.writeDiscard({ ...session, opId });
      } catch (error) {
        setOps(ops);
        throw error;
      }
    });
  }
  /** H0-L01: the progress popover offers the whole remaining batch at once. */
  function retryAllOps() {
    const ids = ops.map((op) => op.opId);
    if (!ids.length) return Promise.resolve();
    return perform("retry-all", async () => {
      for (const opId of ids) await port.writeRetry({ ...session, opId });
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
      } catch (error) {
        setOps(previous);
        throw error;
      }
    });
  }

  // LIB2-3: the header entry is driven by the preview batch and the write ops
  // table only — no timers; progress events and 写入未完成 refreshes feed it.
  const titleFor = (folderId: string) => {
    const work = works.find((item) => item.folderId === folderId)
      ?? rows.find((row) => row.work.folderId === folderId)?.work;
    return libraryWorkLabel(work);
  };
  const checking = rows.filter((row) => row.outcome).length;
  const previewActive = open && rows.length > 0;
  const batchTotal = batch?.folderIds.length ?? 0;
  const batchTerminal = !batch?.ready
    ? 0
    : batch.folderIds.filter((folderId) => {
        const op = ops.find((item) => item.folderId === folderId);
        return !op || op.step === "failed" || Boolean(op.error);
      }).length;
  const batchRunning = Boolean(batch) && batchTerminal < batchTotal;
  const progressRows: ProgressRow[] = [];
  const seen = new Set<string>();
  if (batch) {
    for (const folderId of batch.folderIds) {
      const op = ops.find((item) => item.folderId === folderId);
      const row = rows.find((item) => item.work.folderId === folderId);
      seen.add(folderId);
      if (op) {
        const state = opState(op);
        // H0-L01: every non-terminal op carries its id so an interrupted write
        // (still 写回中) can be retried or discarded too.
        progressRows.push({ folderId, title: titleFor(folderId), state, opId: op.opId });
      } else if (row && !row.outcome) {
        progressRows.push({ folderId, title: titleFor(folderId), state: "fetching" });
      } else if (row?.outcome?.kind === "failed") {
        progressRows.push({ folderId, title: titleFor(folderId), state: "failed", previewRetry: true });
      } else {
        progressRows.push({ folderId, title: titleFor(folderId), state: batch.ready ? "done" : "queued" });
      }
    }
  }
  for (const op of ops) {
    if (seen.has(op.folderId)) continue;
    seen.add(op.folderId);
    const state = opState(op);
    progressRows.push({ folderId: op.folderId, title: titleFor(op.folderId), state, opId: op.opId });
  }
  const progressError = batch?.error ?? "";
  const progressRunning = previewActive || batchRunning;
  const progressVisible = previewActive || Boolean(progressError) || batchRunning || ops.length > 0;
  // H0-L01: the label follows the state — a dead batch of failed / interrupted
  // writes says 写入未完成 N instead of a permanent 刮削中 n/n.
  const progressLabel = previewActive
    ? checking < rows.length
      ? text.progressPreview(checking, rows.length)
      : text.previewDone(rows.length, rows.filter((row) => row.outcome?.kind === "failed").length)
    : batchRunning
      ? text.progressWrite(batchTerminal, batchTotal)
      : text.writeIncomplete(ops.length);
  const progressFailed = progressVisible && !progressRunning;
  return {
    open, rows, ops, works, busy, error, cursor, overwrite, setOverwrite, check, eligible, selected,
    startPreview, retryPreview, chooseCandidate, cancelPreview, commitSelected, retryOp, discardOp, retryAllOps, discardAllOps, refreshOps,
    withSubtitles, setWithSubtitles, findSubtitle, refreshSubtitleStatus, subtitleStates,
    progressRows, progressVisible, progressLabel, progressFailed, progressError,
  };
}
export type ScrapeJob = ReturnType<typeof useScrapeJob>;
