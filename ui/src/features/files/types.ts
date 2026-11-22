import type { BreadcrumbItem, CollectionViewMode } from "../../components";

import type { DriveEntry, DrivePortError } from "../../domain/drive";
export type { DriveCategory, DriveEntry, DrivePortError } from "../../domain/drive";

export type DriveFilter = "all" | "folder" | "file" | "video";
export type DriveSortField = "name" | "modifiedAt" | "sizeBytes";
export type DriveSortDirection = "asc" | "desc";

export interface DriveQueryOptions {
  filterCategory: DriveFilter;
  sortField: DriveSortField;
  sortDirection: DriveSortDirection;
  foldersFirst: boolean;
}

export const DEFAULT_QUERY: DriveQueryOptions = {
  filterCategory: "all", sortField: "modifiedAt", sortDirection: "desc", foldersFirst: true,
};

export interface DriveListInput {
  parentId: string | null;
  cursor?: string | null;
  filterCategory?: DriveFilter | null;
  sortField?: DriveSortField | null;
  sortDirection?: DriveSortDirection | null;
  foldersFirst?: boolean | null;
  expectedSessionId: string;
}

export interface DriveListOutput {
  items: DriveEntry[];
  nextCursor: string | null;
}

export interface DriveEntryDetail extends DriveEntry {
  locationPath: BreadcrumbItem[];
  createdAt: string | null;
  folderStats: { folderCount: number; fileCount: number } | null;
}

export interface DriveGetInput {
  entryId: string;
  expectedSessionId: string;
}

export interface DrivePort {
  getEntry?(input: DriveGetInput): Promise<DriveEntryDetail>;
  listDirectory(input: DriveListInput): Promise<DriveListOutput>;
}

export type FilesLoadStatus = "loading" | "ready" | "empty" | "error";

export type PaginationStatus =
  | "idle"
  | "loading_more"
  | "has_more"
  | "exhausted"
  | "append_error"
  | "reload_required"
  | "stopped_duplicate_cursor";

export interface RequestScope {
  sessionId: string;
  parentId: string | null;
  epoch: number;
  cursor: string | undefined;
  kind: "initial" | "append";
  query: DriveQueryOptions;
}

export interface FilesState {
  sessionId: string;
  parentId: string | null;
  breadcrumbs: BreadcrumbItem[];
  viewMode: CollectionViewMode;
  query: DriveQueryOptions;
  collectionEpoch: number;
  items: DriveEntry[];
  selectedIds: string[];
  requestEpoch: number;
  inFlight: RequestScope | null;
  seenCursors: string[];
  nextCursor: string | null;
  loadStatus: FilesLoadStatus;
  paginationStatus: PaginationStatus;
  error: DrivePortError | null;
}
