import type { BreadcrumbItem, CollectionViewMode } from "../../../components";

import type {
  ApplyDefaultPinsOutput,
  BatchItemResult,
  DriveEntry,
  DrivePortError,
  ReconcileResult,
} from "../../../domain/drive";
import type { RestoreRecord } from "./restoreRecords";
export type { BatchItemResult, DriveCategory, DriveEntry, DrivePortError, DrivePreviewChild, ReconcileResult } from "../../../domain/drive";

export type DriveFilter = "all" | "folder" | "file" | "video";
export type DriveSortField = "name" | "modifiedAt" | "sizeBytes";
export type DriveSortDirection = "asc" | "desc";
export type DriveViewType = "grid" | "list";

export interface FolderDisplayMode {
  folderKey: string;
  sortField: DriveSortField | null;
  sortDirection: DriveSortDirection | null;
  pinFoldersTop: boolean | null;
  viewType: DriveViewType | null;
  orderSettingGlobal: boolean;
  viewSettingGlobal: boolean;
  updatedAtMs: number;
}

export interface DriveDisplaySetInput {
  expectedSessionId: string;
  folderKey: string;
  sortField?: DriveSortField | null;
  sortDirection?: DriveSortDirection | null;
  pinFoldersTop?: boolean | null;
  viewType?: DriveViewType | null;
  orderSettingGlobal?: boolean | null;
  viewSettingGlobal?: boolean | null;
}

export interface DriveQueryOptions {
  filterCategory: DriveFilter;
  sortField: DriveSortField;
  sortDirection: DriveSortDirection;
  foldersFirst: boolean;
}

export const DEFAULT_QUERY: DriveQueryOptions = {
  filterCategory: "all", sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true,
};

export type DriveFacet = "recent" | "starred";

export interface DriveListFacetInput {
  facet: DriveFacet;
  filterCategory?: DriveFilter | null;
  sortField?: DriveSortField | null;
  sortDirection?: DriveSortDirection | null;
  cursor?: string | null;
  expectedSessionId: string;
  /** BRW-B12 event refreshes are local-index reads and never call the provider. */
  localOnly?: boolean;
}

export interface DriveListInput {
  parentId: string | null;
  cursor?: string | null;
  filterCategory?: DriveFilter | null;
  sortField?: DriveSortField | null;
  sortDirection?: DriveSortDirection | null;
  foldersFirst?: boolean | null;
  expectedSessionId: string;
  /** BRW-B12 event refreshes are local-index reads and never call the provider. */
  localOnly?: boolean;
}

export interface DriveListOutput {
  items: DriveEntry[];
  nextCursor: string | null;
}

export interface FolderStats {
  folderCount: number;
  fileCount: number;
  totalSizeBytes: number;
  partial: boolean;
}

export interface DriveEntryDetail extends DriveEntry {
  locationPath: BreadcrumbItem[];
  createdAt: string | null;
  folderStats: FolderStats | null;
  addSource?: string | null;
  sourceLink?: string | null;
}

export interface DriveGetInput {
  entryId: string;
  expectedSessionId: string;
  /** Local-mirror read (breadcrumb path only); never waits for the network (R59-E N1). */
  localOnly?: boolean;
}

export type FolderCreateOutcome =
  | { status: "created"; entry: DriveEntry }
  | { status: "name_conflict"; suggestedName: string };

export type RenameOutcome =
  | { status: "renamed"; entry: DriveEntry }
  | { status: "name_conflict"; suggestedName: string };

export interface DriveBatchResult {
  results: BatchItemResult[];
  targetLabel: string;
}

export interface DriveCreateFolderInput {
  parentId: string | null;
  name: string;
  expectedSessionId: string;
  requestId: string;
}

export interface DriveRenameInput {
  entryId: string;
  newName: string;
  expectedSessionId: string;
  requestId: string;
}

export interface DriveSetStarredInput {
  entryIds: string[];
  starred: boolean;
  expectedSessionId: string;
  requestId: string;
}

export interface DriveListFoldersInput {
  parentId: string | null;
  cursor?: string | null;
  expectedSessionId: string;
}

export interface DriveBatchInput {
  entryIds: string[];
  targetFolderId: string | null;
  expectedSessionId: string;
  requestId: string;
}

export interface DriveReconcileInput {
  mutationReceiptId: string;
  expectedSessionId: string;
}

export type LocalPin = { entryId: string; parentId: string | null; name: string; entryKind: "folder" | "file"; category: import("../../../domain/drive").DriveCategory; pinnedAt: number | null };

export interface DrivePort {
  listPins?(input: { expectedSessionId: string }): Promise<LocalPin[]>;
  applyDefaultPins?(input: { expectedSessionId: string }): Promise<ApplyDefaultPinsOutput>;
  pinEntry?(input: { expectedSessionId: string; pin: LocalPin }): Promise<void>;
  unpinEntry?(input: { expectedSessionId: string; entryId: string }): Promise<void>;
  forceSync?(input: { expectedSessionId: string }): Promise<void>;
  displayList?(input: { expectedSessionId: string }): Promise<{ entries: FolderDisplayMode[] }>;
  displaySet?(input: DriveDisplaySetInput): Promise<FolderDisplayMode>;
  getEntry?(input: DriveGetInput): Promise<DriveEntryDetail>;
  listDirectory(input: DriveListInput): Promise<DriveListOutput>;
  listFacet?(input: DriveListFacetInput): Promise<DriveListOutput>;
  /** STU-B01: persisted first page of a facet for this account, or null. Never calls the network. */
  readFacetSnapshot?(input: DriveListFacetInput): Promise<DriveListOutput | null>;
  subscribeChanges?(input: { expectedSessionId: string }, onEvent: (event: DriveChangeEvent) => void): () => void;
  folderPreviews?(input: { expectedSessionId: string; folderIds: string[] }): Promise<Record<string, import("../../../domain/drive").DrivePreviewChild[]>>;
  requestThumbnailHandles?(input: {
    expectedSessionId: string;
    entries: { entryId: string; modifiedAt?: string | null; /** THC-S14 (PR-3): the tile's single retry after img.onerror. */ retry?: boolean; /** THC-S16: one late upgrade ask for an unloaded handle tile. */ upgrade?: boolean }[];
    /** COL-3g-4: request the SIZE_LARGE rendition (work-page hero video-frame covers). */
    size?: "large";
  }): Promise<{ entryId: string; url: string }[]>;
  cancelThumbnails?(input: {
    expectedSessionId: string;
    entryIds: string[];
  }): Promise<void>;
  createFolder?(input: DriveCreateFolderInput): Promise<FolderCreateOutcome>;
  renameEntry?(input: DriveRenameInput): Promise<RenameOutcome>;
  setStarred?(input: DriveSetStarredInput): Promise<BatchItemResult[]>;
  listFolders?(input: DriveListFoldersInput): Promise<DriveListOutput>;
  moveEntries?(input: DriveBatchInput): Promise<DriveBatchResult>;
  copyEntries?(input: DriveBatchInput): Promise<DriveBatchResult>;
  reconcileMutation?(input: DriveReconcileInput): Promise<ReconcileResult>;
}

export interface DriveChangeEvent {
  accountScope: string;
  parents: (string | null)[];
  facets: DriveFacet[];
}

export type FilesLoadStatus = "loading" | "ready" | "empty" | "error";

export type PaginationStatus =
  | "idle"
  | "loading_more"
  | "has_more"
  | "exhausted"
  | "append_error"
  | "refresh_error"
  | "reload_required"
  | "stopped_duplicate_cursor";

export interface RequestScope {
  sessionId: string;
  parentId: string | null;
  /** BRW-B16: the facet query runs only when parentId is null; a facet + parentId scope lists a folder through the directory path. */
  facet?: DriveFacet | null;
  epoch: number;
  cursor: string | undefined;
  kind: "initial" | "append";
  query: DriveQueryOptions;
  localOnly?: boolean;
  preserveVisible?: boolean;
  /** BRW-B15: keep the painted snapshot without showing an error notice on failure. */
  silent?: boolean;
  /** BRW-B18-R2: on settle, keep loaded rows beyond the response's coverage instead of collapsing to it. */
  keepTailPages?: boolean;
  /** LC-15: follow an index reconcile cursor, but keep the old tail for a partial server head. */
  reconcileInPlace?: boolean;
}

/** FB-03: keeps a just-created entry through a stale in-flight localOnly response. */
export interface RecentCreatedEntry {
  entry: DriveEntry;
  sessionId: string;
  parentId: string | null;
  facet: DriveFacet | null;
  expiresAtMs: number;
}

export interface FilesState {
  sessionId: string;
  parentId: string | null;
  /** BRW-B16: the sidebar tab. facet set + parentId null = the facet list; facet set + parentId set = a folder inside the facet. */
  facet: DriveFacet | null;
  breadcrumbs: BreadcrumbItem[];
  viewMode: CollectionViewMode;
  query: DriveQueryOptions;
  collectionEpoch: number;
  items: DriveEntry[];
  localRefreshItems?: DriveEntry[];
  pendingOverlay: import("../../../domain/pendingOverlay").PendingOverlay<DriveEntry>;
  /**
   * BRW-B18b: the entries the last optimistic move-to-trash removed, at their pre-delete index,
   * stamped with the scope that removed them, so a successful undo can put them back where they
   * were. Cleared on scope/session change and when App's undo target is replaced.
   */
  restorableTrash: RestoreRecord | null;
  /** FB-03: short-lived floor for a folder created in this scope. */
  recentlyCreatedEntries?: RecentCreatedEntry[];
  selectedIds: string[];
  selectionAnchorId: string | null;
  requestEpoch: number;
  inFlight: RequestScope | null;
  seenCursors: string[];
  nextCursor: string | null;
  loadStatus: FilesLoadStatus;
  paginationStatus: PaginationStatus;
  error: DrivePortError | null;
}
