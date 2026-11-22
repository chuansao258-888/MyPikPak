import type { BreadcrumbItem, CollectionViewMode } from "../../components";

export type DriveCategory =
  | "folder"
  | "video"
  | "image"
  | "audio"
  | "doc"
  | "archive"
  | "other";

export interface DriveEntry {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: DriveCategory;
  sizeBytes: number | null;
  modifiedAt: string | null;
}

export interface DriveListInput {
  parentId: string | null;
  cursor?: string;
  expectedSessionId: string;
}

export interface DriveListOutput {
  items: DriveEntry[];
  nextCursor: string | null;
}

export interface DrivePortError {
  code: string;
  messageKey: string;
  retry: "none" | "manual" | "reconcile";
  operationId?: string;
}

export interface DrivePort {
  listDirectory(input: DriveListInput): Promise<DriveListOutput>;
}

export type FilesLoadStatus = "loading" | "ready" | "empty" | "error";

export type PaginationStatus =
  | "idle"
  | "loading_more"
  | "has_more"
  | "exhausted"
  | "append_error"
  | "stopped_duplicate_cursor";

export interface RequestScope {
  sessionId: string;
  parentId: string | null;
  epoch: number;
  cursor: string | undefined;
  kind: "initial" | "append";
}

export interface FilesState {
  sessionId: string;
  parentId: string | null;
  breadcrumbs: BreadcrumbItem[];
  viewMode: CollectionViewMode;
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
