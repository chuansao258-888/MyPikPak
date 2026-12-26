import {
  isScrapeStageEvent,
  type LibraryWork,
  type LibraryWriteOp,
  type ScrapeDetail,
  type ScrapeEvent,
  type ScrapeOutcome,
  type ScrapeProgress,
  type ScrapeSource,
  type ScrapeStage,
} from "../../../domain/library";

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
export function fallbackWork(folderId: string, event?: ScrapeEvent): LibraryWork {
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

export function mergeResultsIntoRows(
  current: PreviewRow[],
  fetched: ScrapeProgress[],
  knownWorks: readonly LibraryWork[],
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
