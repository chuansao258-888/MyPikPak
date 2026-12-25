import {
  applyFilesFinalNames,
  beginRetryInitial,
  patchFilesEntry,
  removeFilesEntries,
} from "./reducer";
import { unpackedPatch } from "./tarResults";
import type { BatchItemResult, DriveFacet, DriveFilter, DrivePort, DriveEntry, FilesState, PaginationStatus } from "./types";
import { isTarName, isZipFileName } from "../../../domain/cloud";
import type { DuplicateScope } from "../../../domain/duplicates";
import type { TarAction } from "../../../domain/pendingOverlay";

export function applyBatchStateChange(
  prev: FilesState,
  kind: "move" | "copy" | "trash" | "star" | "name" | "pack" | "unpack",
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
    case "copy": {
      // SPC-B03: succeeded entries leave the selection; failed and unsent stay.
      const next = succeededIds.length > 0
        ? { ...prev, selectedIds: prev.selectedIds.filter((id) => !succeededIds.includes(id)) }
        : prev;
      return targetFolderId === prev.parentId && succeededIds.length > 0 ? beginRetryInitial(next) : next;
    }
    case "trash":
      return removeFilesEntries(prev, succeededIds);
    case "pack":
      // The server names the archive, so the refresh of the folder brings the row.
      return prev;
    case "unpack":
      // The refresh may be here first, with the name that the server chose.
      return prev.items
        .filter((item) => succeededIds.includes(item.id) && isTarFile(item))
        .reduce((next, item) => patchFilesEntry(next, item.id, unpackedPatch(item)), prev);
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
    && state.paginationStatus !== "refresh_error"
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

/** LC-5: the drive's own folder, directly in the root; the official client never converts it. */
const SYSTEM_PACK_FOLDER = "My Pack";

/**
 * LC-5: 打包为 tar converts folders only, and one file in a run would stop the whole batch.
 * `selectedIds` is compared too: a selected id without a loaded row has no known kind.
 * Recent and Starred also list with a null `parentId`, so the system folder is hidden there as well.
 */
export function canPackSelectionAsTar(entries: DriveEntry[], selectedIds: readonly string[], parentId: string | null): boolean {
  return entries.length > 0
    && entries.length === selectedIds.length
    && entries.every((entry) => entry.kind === "folder" && !(parentId === null && entry.name === SYSTEM_PACK_FOLDER));
}

/** LC-61: the entries whose pack or unpack still runs, in whatever list it began. An unknown outcome ends it too. */
// reuse-ignore: it reads which rows are in a run; TarAction is only the type of its values
export const runningTarActions = (overlay: FilesState["pendingOverlay"]): ReadonlyMap<string, TarAction> =>
  new Map(overlay.flatMap(({ entry, action, status }) => action && status !== "unknown" ? [[entry.id, action] as const] : []));

const isTarFile = (entry: DriveEntry): boolean => entry.kind === "file" && isTarName(entry.name);

/** LC-56: 解包为文件夹 is the way back of a pack, so every selected item has to be a `.tar` file. */
export function canUnpackSelection(entries: DriveEntry[], selectedIds: readonly string[]): boolean {
  return entries.length > 0 && entries.length === selectedIds.length && entries.every(isTarFile);
}

/**
 * LC-10: the selected-files scope compares files only, so a folder in it would be ignored silently.
 * One selected folder searches that folder; a run with a folder in it has no matching scope.
 */
export function duplicateScopeOfSelection(entries: DriveEntry[]): DuplicateScope | null {
  const [first] = entries;
  if (!first) return null;
  if (entries.length === 1 && first.kind === "folder") return { kind: "folder", id: first.id, recursive: true };
  if (entries.some((entry) => entry.kind === "folder")) return null;
  return { kind: "entries", ids: entries.map((entry) => entry.id) };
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
  tarAction?: unknown;
  moveToTrash?: unknown;
}): boolean {
  const { selectedCount, drivePort, onShare, onDownload, tarAction, moveToTrash } = options;
  return Boolean(
    selectedCount > 0 &&
    (onShare ||
      onDownload ||
      tarAction ||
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

export type EntryOpenAction = "folder" | "archive" | "viewer";

/** LC-41 / VWR-B05: every file reaches the viewer (which shows its unsupported
 *  card when the format has no preview), except an archive that keeps its own
 *  dialog. */
export function resolveEntryOpenAction(
  entry: { kind: string; category: string; name?: string },
): EntryOpenAction {
  if (entry.kind === "folder") return "folder";
  return isZipFileName(entry.name ?? "") ? "archive" : "viewer";
}

export function canOpenMediaEntry(
  entry: { kind: string; category: string; name?: string },
  onOpenMedia?: unknown,
): boolean {
  return Boolean(onOpenMedia) && resolveEntryOpenAction(entry) === "viewer";
}
