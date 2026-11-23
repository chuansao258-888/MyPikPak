export type QueueKind = "cloud" | "upload" | "download";

export interface QueueSummaryItem {
  taskId: string;
  name: string;
  state: string;
}

export interface QueueSectionSummary {
  activeCount: number;
  completedCount: number;
  failedCount: number;
  unresolvedCount?: number;
  transferredBytes?: number;
  totalBytes?: number;
  recent: QueueSummaryItem[];
}

export interface QueueSummary {
  sessionId: string;
  cloud?: QueueSectionSummary;
  upload?: QueueSectionSummary;
  download?: QueueSectionSummary;
}
