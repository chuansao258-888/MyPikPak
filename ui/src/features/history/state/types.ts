export type HistoryFilter = "all" | "resumable" | "unavailable";

export type HistoryViewMode = "list" | "grid";

export type HistoryEntryStatus = "resumable" | "unavailable";

export type HistoryGroupKey = "today" | "yesterday" | "last7Days" | "earlier";

export type HistoryClearScope =
  | { kind: "item"; entryId: string }
  | { kind: "all" };

export interface HistoryEntry {
  entryId: string;
  eventId?: string;
  name: string;
  category: "video" | "image" | "audio";
  status: HistoryEntryStatus;
  updatedAt: string;
  positionMs: number;
  durationMs: number;
  thumbnailUrl?: string | null;
  playSeconds?: number;
  playDuration?: number;
  available?: boolean;
}

export interface HistoryViewPreference {
  viewMode: HistoryViewMode;
  filter: HistoryFilter;
}

export interface HistoryListResult {
  entries: HistoryEntry[];
  nextCursor?: HistoryCursor | null;
  nextPageToken?: string | null;
  view?: Partial<HistoryViewPreference>;
}

export interface HistoryCursor {
  updatedAt: number;
  entryId: string;
}

export interface HistoryClearTokenResult {
  token: string;
  affectedCount: number;
  scope?: HistoryClearScope;
}

export interface HistoryClearResult {
  entries: HistoryEntry[];
  historyClearEpoch: number;
}

export interface HistoryPort {
  list(input: {
    filter: HistoryFilter;
    after?: HistoryCursor | null;
    pageToken?: string | null;
    expectedSessionId: string;
  }): Promise<HistoryListResult>;
  snapshot?(input: {
    filter: HistoryFilter;
    expectedSessionId: string;
  }): Promise<HistoryListResult | null>;
  issueClearToken(input: {
    scope: HistoryClearScope;
    expectedSessionId: string;
  }): Promise<HistoryClearTokenResult>;
  clear(input: {
    scope: HistoryClearScope;
    token: string;
    expectedSessionId: string;
  }): Promise<HistoryClearResult>;
  /** TOP-R7: token-less delete of the selected rows (file ids; every event of a file). */
  deleteEntries?(input: {
    entryIds: string[];
    expectedSessionId: string;
  }): Promise<HistoryClearResult>;
  getView?(input: { expectedSessionId: string }): Promise<HistoryViewPreference>;
  setView?(input: {
    viewMode: HistoryViewMode;
    filter: HistoryFilter;
    expectedSessionId: string;
  }): Promise<void>;
}

export interface HistoryPortError {
  code: string;
  messageKey: string;
  retry: "none" | "manual";
}

export interface HistoryGroup {
  key: HistoryGroupKey;
  label: string;
  entries: HistoryEntry[];
}
