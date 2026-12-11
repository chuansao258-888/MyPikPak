export type QueueKind = "cloud" | "upload" | "download";

export interface QueueSummaryItem {
  taskId: string;
  name: string;
  state: string;
  /** BUB-2a: the queue a row came from; the 已完成 tab merges all three. */
  source: QueueKind;
  /** Optional 0..100 progress percentage for active tasks. */
  progressPercent?: number;
  pendingRequestId?: string;
}

export interface QueueSectionSummary {
  activeCount: number;
  completedCount: number;
  failedCount: number;
  unresolvedCount?: number;
  transferredBytes?: number;
  totalBytes?: number;
  /** BUB-2a: the full list for the tab, no longer truncated to three. */
  recent: QueueSummaryItem[];
}

export interface QueueSummary {
  sessionId: string;
  cloud?: QueueSectionSummary;
  upload?: QueueSectionSummary;
  download?: QueueSectionSummary;
  /** BUB-2a: completed/failed rows merged across all three queues. */
  completedRows?: QueueSummaryItem[];
}
