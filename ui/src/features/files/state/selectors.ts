import {
  applyFilesFinalNames,
  beginRetryInitial,
  patchFilesEntry,
  removeFilesEntries,
} from "./reducer";
import type { BatchItemResult, DriveFacet, DriveFilter, DrivePort, DriveEntry, FilesState, PaginationStatus } from "./types";
import { isTextLikeFileName } from "../../../domain/textFiles";

export function applyBatchStateChange(
  prev: FilesState,
  kind: "move" | "copy" | "trash" | "star" | "name",
  results: BatchItemResult[],
  targetFolderId: string | null,
  starred: boolean,
): FilesState {
  const succeededIds = results
    .filter((item) => item.outcome === "succeeded")
    .map((item) => item.entryId);
  switch (kind) {
    case "name":
      return succeededIds.length > 0 ? beginRetryInitial(prev) : prev;
    case "move":
      return targetFolderId === prev.parentId
        ? applyFilesFinalNames(prev, results)
        : removeFilesEntries(prev, succeededIds);
    case "copy":
      return targetFolderId === prev.parentId && succeededIds.length > 0 ? beginRetryInitial(prev) : prev;
    case "trash":
      return removeFilesEntries(prev, succeededIds);
    case "star": {
      if (prev.facet === "starred" && prev.parentId === null && !starred) {
        // M7-D02: un-starring removes the item from the starred facet list at once.
        // BRW-B16: inside a folder opened from the facet the row stays (normal folder).
        return removeFilesEntries(prev, succeededIds);
      }
      let next = prev;
      for (const id of succeededIds) {
        next = patchFilesEntry(next, id, { starred });
      }
      return next;
    }
  }
}

export function getContextItemCount(options: {
  isFolder: boolean;
  singleContextEntry: boolean;
  selectedCount: number;
  drivePort: DrivePort;
  onShare?: unknown;
  moveToTrash?: unknown;
}): number {
  const { isFolder, singleContextEntry, selectedCount, drivePort, onShare, moveToTrash } = options;
  return (
    (isFolder && singleContextEntry ? 1 : 0)
    + (drivePort.getEntry && singleContextEntry ? 1 : 0)
    + (drivePort.setStarred ? 1 : 0)
    + (drivePort.renameEntry && selectedCount === 1 ? 1 : 0)
    + (drivePort.moveEntries ? 1 : 0)
    + (drivePort.copyEntries ? 1 : 0)
    + (onShare ? 1 : 0)
    + (moveToTrash ? 1 : 0)
  );
}

/**
 * LC-1: a listing is empty when its settled page has no visible row and no further page.
 * Optimistic adds and removes change the rows but not `loadStatus`, so the rows decide.
 * A dead or repeated cursor also leaves `nextCursor` null without proving the end of the
 * listing: that state keeps its notice with the reload action.
 */
export function isListingEmpty(state: {
  loadStatus: string;
  items: readonly unknown[];
  nextCursor: string | null;
  paginationStatus: PaginationStatus;
}): boolean {
  return (state.loadStatus === "ready" || state.loadStatus === "empty")
    && state.items.length === 0
    && state.nextCursor === null
    && state.paginationStatus !== "reload_required"
    && state.paginationStatus !== "stopped_duplicate_cursor";
}

export function getSelectedEntries(items: DriveEntry[], selectedIds: string[]): DriveEntry[] {
  const selected = new Set(selectedIds);
  const entries: DriveEntry[] = [];
  for (const item of items) {
    if (selected.has(item.id)) entries.push(item);
  }
  return entries;
}

export function areAllSelected(items: DriveEntry[], selectedIds: string[]): boolean {
  if (items.length === 0 || selectedIds.length !== items.length) return false;
  const selected = new Set(selectedIds);
  for (const item of items) {
    if (!selected.has(item.id)) return false;
  }
  return true;
}

export function hasWriteCapabilities(
  drivePort: DrivePort,
  moveToTrash?: unknown,
  onShare?: unknown,
): boolean {
  return Boolean(
    drivePort.createFolder ||
    drivePort.renameEntry ||
    drivePort.setStarred ||
    drivePort.moveEntries ||
    drivePort.copyEntries ||
    moveToTrash ||
    onShare,
  );
}

export function isSelectionBarOpen(options: {
  selectedCount: number;
  drivePort: DrivePort;
  onShare?: unknown;
  onDownload?: unknown;
  createTarPack?: unknown;
  moveToTrash?: unknown;
}): boolean {
  const { selectedCount, drivePort, onShare, onDownload, createTarPack, moveToTrash } = options;
  return Boolean(
    selectedCount > 0 &&
    (onShare ||
      onDownload ||
      createTarPack ||
      drivePort.setStarred ||
      moveToTrash ||
      (drivePort.listFolders && (drivePort.moveEntries || drivePort.copyEntries)) ||
      (selectedCount === 1 && (drivePort.getEntry || drivePort.renameEntry)) ||
      // BRN-01: batch rename is a selection action for ≥2 entries.
      (selectedCount >= 2 && Boolean(drivePort.renameEntry))),
  );
}

export function getAvailableFilters(parentId: string | null): DriveFilter[] {
  return ["all", "folder", parentId === null ? "video" : "file"];
}

export function getFilesPageTitle(options: {
  facet: DriveFacet | null;
  facetTitleLabel: string;
  isRoot: boolean;
  defaultTitle: string;
  lastBreadcrumbName?: string;
}): string {
  const { facet, facetTitleLabel, isRoot, defaultTitle, lastBreadcrumbName } = options;
  // BRW-B16: only the facet LIST carries the facet name; a folder inside a facet shows the folder.
  if (facet && isRoot) return facetTitleLabel;
  return isRoot ? defaultTitle : lastBreadcrumbName ?? defaultTitle;
}

const PLAYABLE_MEDIA_CATEGORIES = new Set(["image", "video", "audio"]);

export function canOpenMediaEntry(
  entry: { kind: string; category: string; name?: string },
  onOpenMedia?: unknown,
): boolean {
  return Boolean(onOpenMedia)
    && entry.kind === "file"
    && (PLAYABLE_MEDIA_CATEGORIES.has(entry.category) || isTextLikeFileName(entry.name ?? ""));
}
