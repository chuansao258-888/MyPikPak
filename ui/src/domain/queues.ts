export type QueueKind = "cloud" | "upload" | "download";

export type ScrapeRowState = "queued" | "running" | "matched" | "ambiguous" | "not_found" | "failed" | "write_waiting" | "writing" | "written";

export interface ScrapeRecentRow {
  folderId: string;
  name: string;
  state: ScrapeRowState;
}

export interface ScrapeSection {
  phase: "reading" | "looking" | "waiting" | "writing";
  done: number;
  total: number;
  matched: number;
  unmatched: number;
  /** A running look-up counts as 1, a running write batch as 1, waiting results as 0. */
  activeCount: number;
  action: "stop" | "stop_writing" | "discard";
  /** Newest first, at most 50. */
  recent: ScrapeRecentRow[];
  progressHidden?: number;
}

export interface QueueSummaryItem {
  taskId: string;
  name: string;
  state: string;
  /** BUB-2a: the queue a row came from; the 已完成 tab merges all three. */
  source: QueueKind;
  /** Optional 0..100 progress percentage for active tasks. */
  progressPercent?: number;
  pendingRequestId?: string;
  /** LUP-B34: true when this row represents one folder upload job rather than a single file. */
  isFolder?: boolean;
  /** LUPUI2-2: true when a folder job has ended (`done`), false when still open/stopped. */
  folderDone?: boolean;
  /** When a row of the tab 完成 ended, if that is known. */
  completedAt?: string | null;
}

/** UI-64: the newest end first. A row without a time stands last; equal rows keep their order. */
export function byNewestEnd(a: Pick<QueueSummaryItem, "completedAt">, b: Pick<QueueSummaryItem, "completedAt">): number {
  const left = a.completedAt ?? "";
  const right = b.completedAt ?? "";
  return left === right ? 0 : left < right ? 1 : -1;
}

export interface QueueSectionSummary {
  activeCount: number;
  /** LC-70: not in `activeCount`, but cut off by leaving. */
  pausedSendingCount?: number;
  completedCount: number;
  failedCount: number;
  unresolvedCount?: number;
  transferredBytes?: number;
  totalBytes?: number;
  /** BUB-2a: the full list for the tab, no longer truncated to three. */
  recent: QueueSummaryItem[];
  /** F9: folder jobs omitted after the 50-row cap. */
  hiddenFolderCount?: number;
}

export interface QueueSummary {
  sessionId: string;
  cloud?: QueueSectionSummary;
  upload?: QueueSectionSummary;
  download?: QueueSectionSummary;
  /** BUB-2a: completed/failed rows merged across all three queues. */
  completedRows?: QueueSummaryItem[];
  /** F9: finished/failed folder jobs omitted after the 50-row cap. */
  completedHiddenFolderCount?: number;
}

export function transferActiveCount(summary: QueueSummary | null | undefined, scrapeActiveCount = 0): number {
  return (summary?.download?.activeCount ?? 0) + (summary?.upload?.activeCount ?? 0)
    + (summary?.cloud?.activeCount ?? 0) + scrapeActiveCount;
}
