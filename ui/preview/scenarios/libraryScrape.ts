import type {
  LibraryScrapePort, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeOutcome, ScrapeProgress, WriteProgress,
} from "../../src/domain/library";

function outcome(index: number): ScrapeOutcome {
  const candidate: ScrapeCandidate = {
    candidateId: "one", title: "示例作品 · 通常版", cover: "dmm_official_hd",
    tags: 3, actors: 1, directors: 0, fields: ["cover"],
  };
  switch (index % 6) {
    case 1: return { kind: "ambiguous", value: [candidate, { ...candidate, candidateId: "two", title: "示例作品 · 特别版" }] };
    case 2: return { kind: "not_found" };
    case 3: return { kind: "failed", value: "network_failed" };
    case 4: return { kind: "matched", value: { ...candidate, cover: "no_official_cover", fields: [] } };
    case 5: return { kind: "matched", value: { ...candidate, cover: "jav_db_clean" } };
    default: return { kind: "matched", value: candidate };
  }
}

export function syntheticScrape(works: (s: string) => LibraryWork[], account: (s: string) => string): LibraryScrapePort {
  const previews = new Set<(e: ScrapeProgress) => void>();
  const writes = new Set<(e: WriteProgress) => void>();
  const discarded = new Set<string>();
  const results = new Map<string, ScrapeOutcome>();
  const subtitles = new Map<string, "pending" | "done">();
  let active = "";
  let sequence = 0;
  const incomplete: LibraryWriteOp = { opId: "unfinished", folderId: "lib-work-40", step: "upload", error: "drive_space_full" };
  function finish(sessionId: string, jobId: string, folderId: string, opId: string) {
    const work = works(sessionId).find((item) => item.folderId === folderId);
    if (work) work.state = "scraped";
    for (const step of ["upload", "done"] as const) {
      writes.forEach((emit) => emit({ sessionId, jobId, folderId, opId, step, error: null }));
    }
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
    async scrapePreview({ expectedSessionId: sessionId, folderIds }) {
      const jobId = String(++sequence);
      active = jobId;
      results.clear();
      const byId = new Map(works(sessionId).map((w) => [w.folderId, w]));
      let coded = 0;
      folderIds.forEach((folderId, index) => {
        const work = byId.get(folderId);
        const result: ScrapeOutcome = work?.manualCode || work?.code
          ? outcome(coded++) : { kind: "failed", value: "invalid_input" };
        setTimeout(() => {
          if (active !== jobId) return;
          results.set(folderId, result);
          previews.forEach((emit) => emit({ sessionId, jobId, folderId, outcome: result }));
        }, 30 * (index + 1));
      });
      return { jobId };
    },
    async scrapeRetry({ expectedSessionId: sessionId, jobId, folderIds }) {
      if (jobId !== active || !folderIds.length) throw new Error("invalid_input");
      const byId = new Map(works(sessionId).map((w) => [w.folderId, w]));
      folderIds.forEach((folderId, index) => {
        const work = byId.get(folderId);
        const result: ScrapeOutcome = work?.manualCode || work?.code
          ? outcome(0) : { kind: "failed", value: "invalid_input" };
        setTimeout(() => {
          if (active !== jobId) return;
          results.set(folderId, result);
          previews.forEach((emit) => emit({ sessionId, jobId, folderId, outcome: result }));
        }, 30 * (index + 1));
      });
    },
    async scrapeChoose({ jobId, folderId, candidateId }) {
      const current = results.get(folderId);
      const value = current?.kind === "ambiguous" && current.value.find((item) => item.candidateId === candidateId);
      if (!value || jobId !== active) throw new Error("invalid_input");
      results.set(folderId, { kind: "matched", value });
    },
    async scrapeCancel({ jobId }) {
      if (active === jobId) {
        active = "";
        results.clear();
      }
    },
    async scrapeCommit({ expectedSessionId, jobId, folderIds }) {
      if (active !== jobId || folderIds.some((id) => results.get(id)?.kind !== "matched")) throw new Error("invalid_input");
      const opIds = folderIds.map((id) => {
        const op = String(++sequence);
        results.delete(id);
        finish(expectedSessionId, jobId, id, op);
        return op;
      });
      return { opIds };
    },
    async subtitleEnqueue({ expectedSessionId, folderIds }) {
      for (const folderId of folderIds) subtitles.set(`${account(expectedSessionId)}:${folderId}`, "pending");
      setTimeout(() => {
        for (const folderId of folderIds) subtitles.set(`${account(expectedSessionId)}:${folderId}`, "done");
      }, 20);
    },
    async subtitleStatus({ expectedSessionId, folderIds }) {
      return folderIds.map((folderId) => {
        const state = subtitles.get(`${account(expectedSessionId)}:${folderId}`) ?? "none";
        return {
          folderId, state,
          source: state === "done" ? "xunlei" : null,
          lang: state === "done" ? "zh-Hans" : null,
          error: null,
        };
      });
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
