import type {
  LibraryScrapePort, LibrarySubtitleChanged, LibrarySubtitleStatus, LibraryWork, LibraryWriteOp,
  ScrapeCandidate, ScrapeEvent, ScrapeOutcome, ScrapeProgress, WriteProgress,
} from "../../src/domain/library";

/** `lastCovers` (COV-2 e/f): the last two kinds are a marked JavDB cover and a picture that did not come. */
function outcome(index: number, lastCovers = false): ScrapeOutcome {
  const candidate: ScrapeCandidate = {
    candidateId: "one", maker: "示例厂商 A", releaseDate: "2024-03-15", runtimeMin: 121, performers: ["示例演员甲", "示例演员乙"], title: "示例作品 · 通常版", cover: "dmm_official_hd",
    tags: 3, actors: 1, directors: 0, fields: ["cover"],
  };
  switch (index % 6) {
    case 1: return { kind: "ambiguous", value: [candidate, { ...candidate, candidateId: "two", maker: "示例厂商 B", releaseDate: "2023-06-20", runtimeMin: 98, performers: ["示例演员丙"], title: "示例作品 · 特别版 · 这是一段用于展示长名称的中性示例文字，记录一场平静的旅行和沿途风景，以及朋友们共同度过的美好时光和更多日常故事" }] };
    case 2: return { kind: "not_found" };
    case 3: return { kind: "failed", value: "network_failed" };
    case 4: return { kind: "matched", value: { ...candidate, cover: lastCovers ? "cover_unreachable" : "no_official_cover", fields: [] } };
    case 5: return { kind: "matched", value: { ...candidate, cover: lastCovers ? "jav_db_marked" : "jav_db_clean" } };
    default: return { kind: "matched", value: candidate };
  }
}

interface SyntheticRow {
  attempt: number;
  outcome: ScrapeProgress | null;
  written: boolean;
  result: ScrapeOutcome;
}

export interface SyntheticSubtitleHooks {
  fileAdded?: (input: { expectedSessionId: string; folderId: string; name: string }) => void;
  folderChanged?: (input: { expectedSessionId: string; folderId: string }) => void;
}

export function syntheticScrape(
  works: (s: string) => LibraryWork[],
  account: (s: string) => string,
  stepDelayMs = 30,
  lastCovers = false,
  subtitleHooks?: SyntheticSubtitleHooks,
): LibraryScrapePort {
  const previews = new Set<(e: ScrapeEvent) => void>();
  const writes = new Set<(e: WriteProgress) => void>();
  const subtitleHandlers = new Set<(event: LibrarySubtitleChanged) => void>();
  const discarded = new Set<string>();
  const rows = new Map<string, SyntheticRow>();
  const order: string[] = [];
  const timers = new Map<string, Set<ReturnType<typeof setTimeout>>>();
  const subtitles = new Map<string, LibrarySubtitleStatus>();
  let active = "";
  let activeSession = "";
  let sequence = 0;
  let outcomeSequence = 0;
  const incomplete: LibraryWriteOp = { opId: "unfinished", folderId: "lib-work-40", step: "upload", error: "drive_space_full" };

  function clearTimers() {
    for (const set of timers.values()) for (const timer of set) clearTimeout(timer);
    timers.clear();
  }

  function clearFolderTimers(folderId: string) {
    const set = timers.get(folderId);
    if (!set) return;
    for (const timer of set) clearTimeout(timer);
    timers.delete(folderId);
  }

  function schedule(folderId: string, fn: () => void, ms: number) {
    const timer = setTimeout(() => {
      timers.get(folderId)?.delete(timer);
      fn();
    }, ms);
    const set = timers.get(folderId) ?? new Set<ReturnType<typeof setTimeout>>();
    set.add(timer);
    timers.set(folderId, set);
  }

  function resetJob() {
    clearTimers();
    active = "";
    activeSession = "";
    rows.clear();
    order.length = 0;
    outcomeSequence = 0;
  }

  function finish(sessionId: string, jobId: string, folderId: string, opId: string) {
    const work = works(sessionId).find((item) => item.folderId === folderId);
    if (work) work.state = "scraped";
    for (const step of ["upload", "done"] as const) {
      writes.forEach((emit) => emit({ sessionId, jobId, folderId, opId, step, error: null }));
    }
  }

  function emitDetail(sessionId: string, jobId: string, folderId: string, attempt: number, work: LibraryWork | undefined) {
    const code = work?.manualCode ?? work?.code ?? "";
    const title = work?.title ?? work?.folderName ?? "示例作品";
    previews.forEach((emit) => emit({
      sessionId,
      jobId,
      folderId,
      attempt,
      stage: "cover",
      detail: {
        title,
        code,
        performers: ["桜井みお"],
        releaseDate: work?.releaseDate ?? "2025-01-15",
      },
    }));
  }

  function resultFor(work: LibraryWork | undefined): ScrapeOutcome {
    return work?.manualCode || work?.code ? outcome(outcomeSequence++, lastCovers) : { kind: "failed", value: "invalid_input" };
  }

  function emitSubtitle(sessionId: string, status: LibrarySubtitleStatus) {
    for (const handler of [...subtitleHandlers]) handler({ sessionId, status });
  }

  function subtitleName(sessionId: string, folderId: string): string {
    const work = works(sessionId).find((item) => item.folderId === folderId);
    return `${work?.code ?? work?.manualCode ?? work?.folderName ?? folderId}.zh.srt`;
  }

  function scheduleRow(
    jobId: string,
    sessionId: string,
    folderId: string,
    work: LibraryWork | undefined,
    detailAt: number,
    outcomeAt: number,
  ) {
    const row = rows.get(folderId);
    if (!row) return;
    const attempt = row.attempt;
    if (work?.manualCode || work?.code) {
      schedule(folderId, () => {
        const current = rows.get(folderId);
        if (active !== jobId || !current || current.attempt !== attempt || current.outcome || current.written) return;
        emitDetail(sessionId, jobId, folderId, attempt, work);
      }, detailAt);
    }
    schedule(folderId, () => {
      const current = rows.get(folderId);
      if (active !== jobId || !current || current.attempt !== attempt || current.written) return;
      const event: ScrapeProgress = { sessionId, jobId, folderId, attempt, outcome: current.result, refusedBy: null };
      current.outcome = event;
      if (!order.includes(folderId)) order.push(folderId);
      previews.forEach((emit) => emit(event));
    }, outcomeAt);
  }

  return {
    async onScrapeProgress(handler) {
      previews.add(handler);
      return () => previews.delete(handler);
    },
    async onWriteProgress(handler) {
      writes.add(handler);
      return () => writes.delete(handler);
    },
    onSubtitleChanged(handler) {
      subtitleHandlers.add(handler);
      return () => subtitleHandlers.delete(handler);
    },
    async scrapePreview({ expectedSessionId: sessionId, folderIds, placement }) {
      const joining = Boolean(active) && activeSession === sessionId;
      if (!joining) {
        resetJob();
        active = String(++sequence);
        activeSession = sessionId;
      }
      const jobId = active;
      const byId = new Map(works(sessionId).map((w) => [w.folderId, w]));
      const step = Math.max(10, stepDelayMs);
      const detailDelay = step > 100 ? 40 : Math.max(5, Math.floor(step / 2));
      const pendingCount = [...rows.values()].filter((row) => !row.written && !row.outcome).length;
      let frontIndex = 0;
      let addedIndex = 0;
      for (const folderId of folderIds) {
        const work = byId.get(folderId);
        const existing = rows.get(folderId);
        if (existing && placement === "back") continue;
        if (existing) {
          clearFolderTimers(folderId);
          if (existing.outcome || existing.written) {
            existing.attempt += 1;
            existing.outcome = null;
            existing.written = false;
            existing.result = resultFor(work);
          }
          const detailAt = detailDelay * (frontIndex + 1);
          const outcomeAt = step * (frontIndex + 1);
          frontIndex += 1;
          scheduleRow(jobId, sessionId, folderId, work, detailAt, outcomeAt);
        } else {
          rows.set(folderId, { attempt: 1, outcome: null, written: false, result: resultFor(work) });
          const detailAt = detailDelay * (pendingCount + addedIndex + 1);
          const outcomeAt = step * (pendingCount + addedIndex + 1);
          addedIndex += 1;
          scheduleRow(jobId, sessionId, folderId, work, detailAt, outcomeAt);
        }
      }
      return { jobId };
    },
    async scrapeStatus({ expectedSessionId, jobId }) {
      if (!active || activeSession !== expectedSessionId || (jobId && jobId !== active)) {
        throw { code: "operation_not_found" };
      }
      let done = 0;
      let matched = 0;
      let waiting = 0;
      for (const row of rows.values()) {
        if (!row.written && !row.outcome) {
          waiting += 1;
        } else {
          done += 1;
          if (row.outcome?.outcome.kind === "matched") matched += 1;
        }
      }
      return { jobId: active, total: rows.size, done, matched, waiting };
    },
    async scrapeResults({ expectedSessionId, jobId, cursor, limit }) {
      if (!active || activeSession !== expectedSessionId || jobId !== active) {
        throw { code: "operation_not_found" };
      }
      if (limit < 1 || limit > 500) throw { code: "invalid_input" };
      let start = 0;
      if (cursor) {
        const sep = cursor.lastIndexOf(":");
        if (sep < 0 || cursor.slice(0, sep) !== jobId) throw { code: "invalid_input" };
        const parsed = Number(cursor.slice(sep + 1));
        if (!Number.isInteger(parsed) || parsed < 0 || parsed > order.length) throw { code: "invalid_input" };
        start = parsed;
      }
      const page: ScrapeProgress[] = [];
      let nextCursor: string | null = null;
      for (let index = start; index < order.length; index += 1) {
        const event = rows.get(order[index]!)?.outcome;
        if (!event) continue;
        if (page.length === limit) {
          nextCursor = `${jobId}:${index}`;
          break;
        }
        page.push(event);
      }
      return { rows: page, nextCursor };
    },
    async scrapeRetry({ expectedSessionId: sessionId, jobId, folderIds }) {
      if (jobId !== active || !folderIds.length) throw new Error("invalid_input");
      const byId = new Map(works(sessionId).map((w) => [w.folderId, w]));
      const step = Math.max(10, stepDelayMs);
      folderIds.forEach((folderId, index) => {
        const row = rows.get(folderId);
        if (!row) return;
        clearFolderTimers(folderId);
        const attempt = row.attempt + 1;
        row.attempt = attempt;
        row.outcome = null;
        const work = byId.get(folderId);
        const result: ScrapeOutcome = work?.manualCode || work?.code
          ? outcome(0) : { kind: "failed", value: "invalid_input" };
        row.result = result;
        scheduleRow(jobId, sessionId, folderId, work, step * (index + 1), step * (index + 1));
      });
    },
    async scrapeChoose({ expectedSessionId: sessionId, jobId, folderId, candidateId }) {
      const row = rows.get(folderId);
      const current = row?.outcome?.outcome;
      const value = current?.kind === "ambiguous" && current.value.find((item) => item.candidateId === candidateId);
      if (!row || !value || jobId !== active) throw new Error("invalid_input");
      const attempt = row.attempt + 1;
      row.attempt = attempt;
      const event: ScrapeProgress = { sessionId, jobId, folderId, attempt, outcome: { kind: "matched", value }, refusedBy: null };
      row.outcome = event;
      previews.forEach((emit) => emit(event));
    },
    async scrapeCancel({ jobId }) {
      if (active === jobId) resetJob();
    },
    async scrapeCommit({ expectedSessionId, jobId, folderIds }) {
      if (active !== jobId || folderIds.some((id) => rows.get(id)?.outcome?.outcome.kind !== "matched")) {
        throw new Error("invalid_input");
      }
      const opIds = folderIds.map((id) => {
        const op = String(++sequence);
        const row = rows.get(id);
        if (row) {
          clearFolderTimers(id);
          row.outcome = null;
          row.written = true;
        }
        finish(expectedSessionId, jobId, id, op);
        return op;
      });
      if ([...rows.values()].every((row) => row.written)) resetJob();
      return { opIds };
    },
    async subtitleEnqueue({ expectedSessionId, folderIds }) {
      const scope = account(expectedSessionId);
      const queued = folderIds.map((folderId) => {
        const key = `${scope}:${folderId}`;
        const alreadyDone = subtitles.get(key)?.state === "done";
        const running: LibrarySubtitleStatus = {
          folderId, state: "running", source: null, lang: null, error: null,
        };
        subtitles.set(key, running);
        emitSubtitle(expectedSessionId, running);
        return { key, folderId, alreadyDone };
      });
      setTimeout(() => {
        for (const { key, folderId, alreadyDone } of queued) {
          if (!alreadyDone) {
            subtitleHooks?.fileAdded?.({ expectedSessionId, folderId, name: subtitleName(expectedSessionId, folderId) });
          }
          const done: LibrarySubtitleStatus = {
            folderId, state: "done", source: "xunlei", lang: "zh-Hans", error: null,
          };
          subtitles.set(key, done);
          emitSubtitle(expectedSessionId, done);
          if (!alreadyDone) subtitleHooks?.folderChanged?.({ expectedSessionId, folderId });
        }
      }, 20);
    },
    async subtitleStatus({ expectedSessionId, folderIds }) {
      // Like the host: a work whose subtitles were never searched has no entry.
      return folderIds.flatMap((folderId) => subtitles.get(`${account(expectedSessionId)}:${folderId}`) ?? []);
    },
    async writeOpsList({ expectedSessionId }) {
      return discarded.has(account(expectedSessionId)) || !works(expectedSessionId).some((w) => w.folderId === incomplete.folderId)
        ? [] : [incomplete];
    },
    async writeRetry({ expectedSessionId, opId }) {
      discarded.add(account(expectedSessionId));
      finish(expectedSessionId, opId, incomplete.folderId, opId);
    },
    async writeDiscard({ expectedSessionId }) {
      discarded.add(account(expectedSessionId));
    },
  };
}
