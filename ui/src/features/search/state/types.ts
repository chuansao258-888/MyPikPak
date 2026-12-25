import type { DrivePortError } from "../../files";
import type { NamesTakenInput, NamesTakenResult } from "../../../domain/namesTaken";
import type { PendingOverlay } from "../../../domain/pendingOverlay";

/** Locally mirrored resolve outcome (feature isolation rule 3). */
export type ShareResolveOutcome =
  | { status: "ok"; shareCode?: string }
  | { status: "passcode_required"; shareCode?: string }
  | { status: "unavailable"; shareCode?: string; reason: "expired" | "revoked" | "not_found" };

export type SearchFilter = "starred" | "audio" | "image" | "video" | "folder" | "shared" | "uploaded";

export type CoverageSource = "none" | "local" | "server";
export type CoverageCompleteness = "none" | "complete" | "partial";
export type CoverageReason = "limit";
export type SearchIndexPhase = "not_built" | "building" | "active" | "failed";

export interface SearchCoverage {
  source: CoverageSource;
  completeness: CoverageCompleteness;
  reason: CoverageReason | null;
}

export interface SearchTextRange {
  start: number;
  end: number;
}

export interface SearchHit {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: "folder" | "video" | "image" | "audio" | "doc" | "archive" | "other";
  sizeBytes: number | null;
  modifiedAt: string | null;
  starred: boolean;
  parentId: string | null;
  locationLabel: string;
  /** LC-6: ids of the folders above the entry, as far as the local index knows them. */
  ancestorIds?: string[];
  matchedRanges: SearchTextRange[];
}

export interface SearchQueryResult {
  items: SearchHit[];
  nextCursor: string | null;
  coverage: SearchCoverage;
  sortApplied?: boolean;
}

export interface SearchIndexStatus {
  phase: SearchIndexPhase;
  generation: number | null;
  coverage: SearchCoverage;
  scannedDirectories: number;
  indexedEntries: number;
  supportedFilters: SearchFilter[];
  lastError: string | null;
}

export interface SearchQueryInput {
  keyword: string;
  filter?: SearchFilter | null;
  cursor?: string | null;
  expectedSessionId: string;
}

export interface SearchSessionInput {
  expectedSessionId: string;
}

export interface SearchHistoryRemoveInput {
  keyword: string;
  expectedSessionId: string;
}

export interface SearchPort {
  query(input: SearchQueryInput): Promise<SearchQueryResult>;
  historyList(input: SearchSessionInput): Promise<string[]>;
  historyRemove(input: SearchHistoryRemoveInput): Promise<string[]>;
  historyClear(input: SearchSessionInput): Promise<string[]>;
  indexStatus(input: SearchSessionInput): Promise<SearchIndexStatus>;
  rebuild?(input: SearchSessionInput): Promise<SearchIndexStatus>;
  cancelRebuild(input: SearchSessionInput): Promise<SearchIndexStatus>;
  /** BRN-05: read-only sibling names for batch rename conflict checks. */
  siblingNames?(input: SearchSiblingNamesInput): Promise<SearchSiblingNamesEntry[]>;
  /** NAM-2: exact-name lookup in the local index for card inline hints and uploads. */
  namesTaken?(input: NamesTakenInput): Promise<NamesTakenResult>;
}

export interface SearchSiblingNamesInput {
  expectedSessionId: string;
  entryIds: string[];
}

export interface SearchSiblingNamesEntry {
  entryId: string;
  parentId: string | null;
  siblingNames: string[];
}

export interface SearchRequest {
  keyword: string;
  filter: SearchFilter | null;
  epoch: number;
  cursor: string | undefined;
  kind: "initial" | "append";
}

export interface SearchPageState {
  sessionId: string;
  keyword: string;
  filter: SearchFilter | null;
  epoch: number;
  request: SearchRequest | null;
  items: SearchHit[];
  /** B13 operations share the Files overlay so re-queries cannot resurrect a pending hit. */
  pendingOverlay: PendingOverlay<SearchHit>;
  selectedIds: string[];
  selectionAnchorId: string | null;
  seenCursors: string[];
  nextCursor: string | null;
  loadStatus: "idle" | "loading" | "ready" | "empty" | "error";
  paginationStatus:
    | "idle"
    | "loading_more"
    | "has_more"
    | "exhausted"
    | "append_error"
    | "reload_required"
    | "stopped_duplicate_cursor";
  coverage: SearchCoverage;
  sortApplied: boolean;
  error: DrivePortError | null;
}
