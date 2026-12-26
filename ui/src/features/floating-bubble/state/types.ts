export type Tab = "download" | "upload" | "cloud" | "scrape" | "completed";
export type FailedKind = "cloud" | "upload" | "download";

export const TAB_ORDER: readonly Tab[] = ["download", "upload", "cloud", "scrape", "completed"];
const TAB_ORDER_WITHOUT_SCRAPE: readonly Tab[] = ["download", "upload", "cloud", "completed"];
export function shownTabs(hasScrape: boolean): readonly Tab[] {
  return hasScrape ? TAB_ORDER : TAB_ORDER_WITHOUT_SCRAPE;
}
export const PANEL_WIDTH = 376;
export const PANEL_HEIGHT = 266.4;
export const BALL = 56;
export const MARGIN = 8;
export const DRAG_THRESHOLD = 5;
export const LEAVE_DELAY = 120;

export interface Insets {
  right: number;
  bottom: number;
}

/** BUB-2c: the remove/clear surface the bubble needs, structurally satisfied
 *  by `CloudPort`; the feature never imports another feature's port type. */
export interface BubbleCloudPort {
  removeTask(input: {
    expectedSessionId: string;
    taskId: string;
    deleteFiles?: boolean;
  }): Promise<boolean>;
  clearTasks?(input: {
    expectedSessionId: string;
    scope: "active" | "completed" | "all";
    deleteFiles?: boolean;
  }): Promise<{ cleared: number }>;
}

/** BUB-2c/2d: the local-record removal the bubble needs from `TransferPort`. */
export interface BubbleTransferPort {
  removeRecords(input: {
    transferIds: string[];
    deleteLocalFiles: boolean;
    expectedSessionId: string;
  }): Promise<unknown>;
}

/** LUP-B34: folder job cancel/remove surface for the floating bubble. */
export interface BubbleFolderJobsPort {
  controlUploadFolders(input: {
    expectedSessionId: string;
    jobIds: string[];
    action: "pause" | "resume" | "cancel" | "retry_failed" | "remove";
  }): Promise<unknown>;
}
