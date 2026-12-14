import { useEffect, useRef, useState } from "react";
import { newRequestId } from "../../../domain/id";
import type {
  LibraryPort, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeOutcome, ScrapeProgress,
} from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.scrape;
export interface PreviewRow {
  work: LibraryWork;
  outcome?: ScrapeOutcome;
  checked: boolean;
  choosing?: boolean;
  step?: LibraryWriteOp["step"];
}

export function useScrapeJob(port: LibraryPort, expectedSessionId: string, reload: () => Promise<void>, works: LibraryWork[] = []) {
  const session = { expectedSessionId };
  const [open, setOpen] = useState(false);
  const [rows, setRows] = useState<PreviewRow[]>([]);
  const [ops, setOps] = useState<LibraryWriteOp[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [overwrite, setOverwrite] = useState(false);
  const [cursor, setCursor] = useState<string | null>(null);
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
    // Fast sources may finish before the preview invoke resolves.
    if (early.current) {
      early.current.push(event);
    } else if (event.jobId === job.current) {
      patch(event.folderId, { outcome: event.outcome, checked: event.outcome.kind === "matched" });
    }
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
        if (disposed || event.sessionId !== expectedSessionId || event.jobId !== action.current) return;
        patch(event.folderId, { step: event.error ? "failed" : event.step, checked: false });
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
    setOpen(true);
    setRows([]);
    setCursor(null);
    setError("");
    setOverwrite(false);
    void refreshOps();
    pending.current = pending.current.then(async () => {
      await ready.current;
      if (token !== generation.current) return;
      const batch = selection ?? [];
      if (!selection) {
        let next = after;
        do {
          const page = await port.worksPage({
            ...session, sort: "added", cursor: next, limit: Math.min(96, 500 - batch.length),
            filter: { actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: "unscraped", subtitle: null },
          });
          if (token !== generation.current) return;
          batch.push(...page.works);
          next = page.nextCursor;
        } while (next && batch.length < 500);
        setCursor(next);
      }
      if (!batch.length) return;
      setRows(batch.map((work) => ({ work, checked: false })));
      early.current = [];
      const result = await port.scrapePreview({
        ...session, requestId: newRequestId(), folderIds: batch.map((w) => w.folderId),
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
  function commitSelected() {
    const jobId = job.current;
    if (!jobId || !selected.length) return;
    return perform(jobId, async () => {
      const folderIds = selected.map((row) => row.work.folderId);
      await port.scrapeCommit({ ...session, jobId, folderIds, overwriteCover: overwrite });
      if (job.current === jobId) {
        setRows((items) => items.map((row) => folderIds.includes(row.work.folderId)
          ? { ...row, checked: false, step: "done" } : row));
      }
    });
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
  return {
    open, rows, ops, works, busy, error, cursor, overwrite, setOverwrite, check, eligible, selected,
    startPreview, chooseCandidate, cancelPreview, commitSelected, retryOp, discardOp, refreshOps,
  };
}
export type ScrapeJob = ReturnType<typeof useScrapeJob>;
