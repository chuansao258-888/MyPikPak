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
  /** LC89-R4: when the site may answer again; a time of day stays right while the row stands. */
  retryAt?: number | null;
  checked: boolean;
  choosing?: boolean;
  step?: LibraryWriteOp["step"];
  stage?: ScrapeStage;
  /** SCT-4 c: the core refused to write this work; the code, or null without one. Only a new look-up helps. */
  refused?: string | null;
  /** D4: 不写入. */
  skipped?: boolean;
}

const CHECK_REQUIRED_CODES = new Set(["scrape_check_required", "library.scrape.check_required"]);

export function needsCheck(row: PreviewRow) {
  return !row.step && row.outcome?.kind === "failed" && CHECK_REQUIRED_CODES.has(row.outcome.value);
}

// UI-77: Failed rows have nothing to choose.
export function rowFailed(row: PreviewRow) {
  if (needsCheck(row)) return false;
  return row.step ? row.step === "failed" : row.refused !== undefined || row.outcome?.kind === "failed" || row.outcome?.kind === "not_found";
}

/** The place of each work in the look-up, so that one that comes back from the writes stands where it was. */
export class RowOrder {
  private readonly ranks = new Map<string, number>();
  private first = 0;
  private last = 0;

  front(folderIds: readonly string[]) {
    this.first -= folderIds.length;
    folderIds.forEach((id, index) => this.ranks.set(id, this.first + index));
  }

  back(folderIds: readonly string[]) {
    for (const id of folderIds) this.ranks.set(id, this.last++);
  }

  sort(rows: readonly PreviewRow[]): PreviewRow[] {
    const ranked = rows.map((row) => ({ row, rank: this.ranks.get(row.work.folderId) ?? this.last }));
    return ranked.sort((left, right) => left.rank - right.rank).map(({ row }) => row);
  }
}

const retryTime = (afterMs: number | null | undefined) => afterMs == null ? null : Date.now() + afterMs;

/** LIB-B29/LIB-B31: per-row event transition. Events of an older attempt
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
      ...(newer ? { outcome: undefined, refusedBy: undefined, retryAt: undefined, checked: false, choosing: false } : {}),
    };
  }

  return {
    ...row,
    attempt,
    outcome: event.outcome,
    refusedBy: event.refusedBy,
    retryAt: retryTime(event.retryAfterMs),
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
