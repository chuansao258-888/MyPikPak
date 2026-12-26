import type { QueueSectionSummary, QueueSummaryItem } from "../../../domain/queues";
import type { Tab } from "./types";

export interface BubbleTabData {
  cloud: QueueSectionSummary | undefined;
  upload: QueueSectionSummary | undefined;
  download: QueueSectionSummary | undefined;
  completedRows: QueueSummaryItem[];
  completedHiddenFolderCount: number;
}

export function bubbleRowsForTab(item: Tab, data: BubbleTabData): QueueSummaryItem[] {
  switch (item) {
    case "download": return data.download?.recent ?? [];
    case "upload": return data.upload?.recent ?? [];
    case "cloud": return data.cloud?.recent ?? [];
    case "scrape": return [];
    case "completed": return data.completedRows;
    default: {
      const exhaustive: never = item;
      return exhaustive;
    }
  }
}

export function bubbleHiddenFoldersForTab(item: Tab, data: BubbleTabData): number {
  switch (item) {
    case "upload": return data.upload?.hiddenFolderCount ?? 0;
    case "completed": return data.completedHiddenFolderCount;
    case "download":
    case "cloud":
    case "scrape":
      return 0;
    default: {
      const exhaustive: never = item;
      return exhaustive;
    }
  }
}
