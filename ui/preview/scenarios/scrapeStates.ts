import type { LibraryPort, LibraryWorkDetail, LibraryWriteOp, ScrapeCandidate, ScrapeEvent, ScrapeOutcome, ScrapeProgress, WriteProgress } from "../../src/domain/library";
import type { PreviewSwitches } from "./switches";

type State = NonNullable<PreviewSwitches["scrape"]>;
const JOB = "preview-scrape";
const candidate: ScrapeCandidate = { candidateId: "one", maker: "示例厂商 A", releaseDate: "2024-03-15", runtimeMin: 121, performers: ["示例演员甲", "示例演员乙"], title: "影库示例作品", cover: "dmm_official_hd", tags: 0, actors: 0, directors: 0, fields: ["cover"] };

function result(index: number): { outcome: ScrapeOutcome; refusedBy?: "jav_db"; retryAfterMs?: number } {
  const covers = ["no_official_cover", "cover_unreachable", "jav_db_clean", "jav_db_marked"] as const;
  if (index < 4) return { outcome: { kind: "matched", value: { ...candidate, cover: covers[index]!, fields: index < 2 ? [] : ["cover"] } } };
  if (index === 4) return { outcome: { kind: "matched", value: { ...candidate, fields: [], removedActors: ["示例演员丙"] } } };
  if (index < 7) return { outcome: { kind: "matched", value: candidate } };
  if (index < 9) return { outcome: { kind: "ambiguous", value: [candidate, { ...candidate, candidateId: "two", maker: "示例厂商 B", releaseDate: "2023-06-20", runtimeMin: 98, performers: ["示例演员丙"], title: "影库示例作品 · 版本二 · 这是一段用于展示长名称的中性示例文字，记录一场平静的旅行和沿途风景，以及朋友们共同度过的美好时光和更多日常故事" }] } };
  if (index < 11) return { outcome: { kind: "not_found" } };
  if (index === 11) return { outcome: { kind: "failed", value: "network_failed" } };
  return { outcome: { kind: "failed", value: "network_failed" }, refusedBy: "jav_db", retryAfterMs: 125000 };
}

export function scrapeStatePort(base: LibraryPort, state: State, site?: PreviewSwitches["site"]): LibraryPort {
  const count = state === "many" ? 2879 : state === "check" ? 2 : state === "writing" ? 25 : state === "running" ? 12 : state === "waiting" ? 13 : state === "writeRefused" || state === "space" ? 4 : 0;
  const ids = Array.from({ length: count }, (_, index) => state === "writeRefused" && index === 2 ? "sct-work-refused" : `sct-work-${index + 1}`);
  const events = new Map<string, ScrapeProgress>();
  const completed = new Set<string>();
  const previews = new Set<(event: ScrapeEvent) => void>();
  const writes = new Set<(event: WriteProgress) => void>();
  let session = "";
  let active = count > 0;
  let stopped = false;
  let released = false;
  let needed = state === "check" || site === "closed";
  const ops: LibraryWriteOp[] = state === "unfinished" ? [
    { opId: "sct-op-1", folderId: "sct-work-1", step: "upload", error: "network_failed" },
    { opId: "sct-op-2", folderId: "sct-work-2", step: "replace", error: "permission_denied" },
    { opId: "sct-op-3", folderId: "sct-work-3", step: "commit", error: "drive_space_full" },
  ] : [];
  const emitResult = (id: string, index: number) => {
    if (!active || stopped || events.has(id)) return;
    const item = state === "check" ? { outcome: { kind: "failed", value: "scrape_check_required" } as ScrapeOutcome }
      : state === "waiting" || state === "running" ? result(index) : { outcome: { kind: "matched", value: candidate } as ScrapeOutcome };
    const event: ScrapeProgress = { sessionId: session, jobId: JOB, folderId: id, attempt: 1, ...item };
    events.set(id, event);
    previews.forEach((handler) => handler(event));
  };
  const bind = (id: string) => {
    if (session) return;
    session = id;
    if (state !== "running") ids.forEach(emitResult);
    else ids.forEach((folderId, index) => {
      if (index >= 9) return;
      setTimeout(() => {
        if (!active || stopped) return;
        previews.forEach((handler) => handler({ sessionId: session, jobId: JOB, folderId, attempt: 1, stage: "metadata" }));
      }, index * 400 + 100);
      setTimeout(() => emitResult(folderId, index), (index + 1) * 400);
    });
  };
  if (state === "running") globalThis.__previewScrape = { finish: () => {
    if (released) return;
    released = true;
    ids.slice(9).forEach((id, index) => setTimeout(() => {
      if (!active || stopped) return;
      previews.forEach((handler) => handler({ sessionId: session, jobId: JOB, folderId: id, attempt: 1, stage: "cover" }));
      emitResult(id, index + 9);
    }, (index + 1) * 400));
  } };
  const check = (expectedSessionId: string, jobId?: string | null) => {
    bind(expectedSessionId);
    if (!active || session !== expectedSessionId || (jobId && jobId !== JOB)) throw { code: "operation_not_found" };
  };
  const detail = (folderId: string): LibraryWorkDetail => ({
    folderId, code: `示例-${folderId.slice(9)}`, manualCode: null, title: `影库示例作品 ${folderId.slice(9)}`,
    originalTitle: null, releaseDate: null, runtimeMin: null, rating: null, plot: null, source: null,
    state: "unscraped", actors: [], directors: [], tags: [], series: null, studio: null, label: null,
  });
  return {
    ...base,
    async onScrapeProgress(handler) { previews.add(handler); return () => previews.delete(handler); },
    async onWriteProgress(handler) { writes.add(handler); return () => writes.delete(handler); },
    async scrapeStatus({ expectedSessionId, jobId }) {
      check(expectedSessionId, jobId);
      return { jobId: JOB, total: ids.length, done: events.size + completed.size, matched: [...events.values()].filter((e) => e.outcome.kind === "matched").length, waiting: ids.length - events.size - completed.size };
    },
    async scrapeResults({ expectedSessionId, jobId, cursor, limit }) {
      check(expectedSessionId, jobId);
      const start = cursor ? Number(cursor) : 0;
      if (!Number.isInteger(start) || start < 0 || limit < 1 || limit > 500) throw { code: "invalid_input" };
      const rows = ids.flatMap((id) => events.has(id) ? [events.get(id)!] : []);
      return { rows: rows.slice(start, start + limit), nextCursor: start + limit < rows.length ? String(start + limit) : null };
    },
    async scrapePreview({ expectedSessionId, folderIds, placement }) {
      bind(expectedSessionId);
      if (session !== expectedSessionId) throw { code: "operation_not_found" };
      active = true;
      stopped = false;
      folderIds.forEach((folderId, index) => {
        const previous = ids.indexOf(folderId);
        if (previous >= 0 && placement === "back") return;
        if (previous < 0) ids.push(folderId);
        events.delete(folderId);
        completed.delete(folderId);
        setTimeout(() => emitResult(folderId, index), (index + 1) * 400);
      });
      return { jobId: JOB };
    },
    async siteOpen({ expectedSessionId }) {
      if (state !== "check") return { passed: false };
      if (session && session !== expectedSessionId) return { passed: false };
      if (site === "closed") return { passed: false };
      await new Promise<void>((resolve) => setTimeout(resolve, 600));
      needed = false;
      return { passed: true };
    },
    async siteState() { return { known: false, needed }; },
    async scrapeRetry({ expectedSessionId, jobId, folderIds }) {
      check(expectedSessionId, jobId);
      folderIds.forEach((id) => {
        const event: ScrapeProgress = { sessionId: session, jobId: JOB, folderId: id, attempt: (events.get(id)?.attempt ?? 0) + 1, outcome: { kind: "matched", value: candidate } };
        events.set(id, event); previews.forEach((handler) => handler(event));
      });
    },
    async scrapeChoose({ expectedSessionId, jobId, folderId, candidateId }) {
      check(expectedSessionId, jobId);
      const old = events.get(folderId);
      const choice = old?.outcome.kind === "ambiguous" ? old.outcome.value.find((item) => item.candidateId === candidateId) : undefined;
      if (!choice) throw { code: "invalid_input" };
      const event: ScrapeProgress = { sessionId: session, jobId: JOB, folderId, attempt: (old?.attempt ?? 0) + 1, outcome: { kind: "matched", value: choice } };
      events.set(folderId, event); previews.forEach((handler) => handler(event));
    },
    async scrapeCancel({ expectedSessionId, jobId }) { check(expectedSessionId, jobId); stopped = true; active = false; },
    async scrapeCommit({ expectedSessionId, jobId, folderIds }) {
      check(expectedSessionId, jobId);
      if (folderIds.some((id) => events.get(id)?.outcome.kind !== "matched")) throw { code: "invalid_input" };
      if (state === "writeRefused" && folderIds.includes("sct-work-refused")) throw { code: "permission_denied" };
      const opIds = folderIds.map((id) => `op-${id}`);
      for (const [index, folderId] of folderIds.entries()) {
        const opId = opIds[index]!;
        if (state === "writing" || state === "space") await new Promise<void>((resolve) => setTimeout(resolve, 300));
        if (state === "space" && index >= 2) {
          for (const [offset, id] of folderIds.slice(index).entries()) {
            events.delete(id);
            completed.add(id);
            ops.push({ opId: opIds[index + offset]!, folderId: id, step: "upload", error: "drive_space_full" });
          }
          throw { code: "drive_space_full" };
        }
        for (const step of ["organize", "upload", "replace", "commit", "done"] as const) {
          writes.forEach((handler) => handler({ sessionId: session, jobId: JOB, folderId, opId, step, error: null }));
        }
        events.delete(folderId);
        completed.add(folderId);
      }
      return { opIds };
    },
    async writeOpsList({ expectedSessionId }) { bind(expectedSessionId); return session === expectedSessionId ? ops.map((op) => ({ ...op })) : []; },
    async writeRetry({ expectedSessionId, opId }) {
      bind(expectedSessionId);
      const index = ops.findIndex((op) => op.opId === opId);
      if (session !== expectedSessionId || index < 0) throw { code: "operation_not_found" };
      if (opId === "sct-op-2") throw { code: "permission_denied" };
      const op = ops.splice(index, 1)[0]!;
      writes.forEach((handler) => handler({ ...op, sessionId: session, jobId: JOB, step: "done", error: null }));
    },
    async writeDiscard({ expectedSessionId, opId }) {
      bind(expectedSessionId);
      const index = ops.findIndex((op) => op.opId === opId);
      if (session === expectedSessionId && index >= 0) ops.splice(index, 1);
    },
    async workDetails({ expectedSessionId, folderIds }) {
      bind(expectedSessionId);
      if (session !== expectedSessionId) return [];
      const synthetic = folderIds.filter((id) => id.startsWith("sct-work-")).map(detail);
      return [...synthetic, ...await base.workDetails({ expectedSessionId, folderIds: folderIds.filter((id) => !id.startsWith("sct-work-")) })];
    },
  };
}

declare global { var __previewScrape: { finish(): void } | undefined; }
