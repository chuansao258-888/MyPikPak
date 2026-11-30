import type {
  DriveFacet,
  DriveQueryOptions,
  DriveSortDirection,
  DriveSortField,
  DriveViewType,
  FolderDisplayMode,
} from "./types";

export interface ResolvedDisplayMode {
  sortField: DriveSortField;
  sortDirection: DriveSortDirection;
  foldersFirst: boolean;
  viewMode: DriveViewType;
  orderSettingGlobal: boolean;
  viewSettingGlobal: boolean;
}

export const GLOBAL_DISPLAY_KEY = "global";
export const SEARCH_DISPLAY_KEY = "search";

/** Session-scoped display-mode store controller (owned by app, typed in the
 * files feature so no feature needs to import app/**). */
export interface DriveDisplayModesController {
  loaded: boolean;
  version: number;
  resolve: (folderKey: string) => ResolvedDisplayMode;
  saveSort: (
    folderKey: string,
    sort: { sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean },
  ) => void;
  saveView: (folderKey: string, viewMode: DriveViewType) => void;
  toggleOrderGlobal: (
    currentSort?: { sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean },
  ) => void;
  toggleViewGlobal: (currentView?: DriveViewType) => void;
  flush?: (folderKey: string) => Promise<void>;
}

/** BRW-B16.5: the facet keys address the facet list itself; a folder opened inside a
 * facet keys by its own id, like every other folder. */
export function folderDisplayKey(parentId: string | null, facet: DriveFacet | null): string {
  if (parentId === null && facet === "recent") return "facet:recent";
  if (parentId === null && facet === "starred") return "facet:starred";
  return parentId && parentId.trim().length > 0 ? `folder:${parentId}` : "folder:root";
}

export function resolveDisplayMode(
  map: ReadonlyMap<string, FolderDisplayMode>,
  folderKey: string,
): ResolvedDisplayMode {
  const global = map.get(GLOBAL_DISPLAY_KEY);
  const folder = map.get(folderKey);
  const orderSettingGlobal = global?.orderSettingGlobal ?? false;
  const viewSettingGlobal = global?.viewSettingGlobal ?? false;
  const sortSource = orderSettingGlobal ? global : folder;
  const sortField = sortSource?.sortField ?? global?.sortField ?? "modifiedAt";
  const sortDirection = sortSource?.sortDirection ?? global?.sortDirection ?? "desc";
  const foldersFirst = sortSource?.pinFoldersTop ?? global?.pinFoldersTop ?? true;
  const viewSource = viewSettingGlobal ? global : folder;
  const viewMode = viewSource?.viewType ?? global?.viewType ?? "grid";
  return {
    sortField,
    sortDirection,
    foldersFirst,
    viewMode,
    orderSettingGlobal,
    viewSettingGlobal,
  };
}

export function applyResolvedSortToQuery(
  query: DriveQueryOptions,
  resolved: ResolvedDisplayMode,
): DriveQueryOptions {
  return {
    ...query,
    sortField: resolved.sortField,
    sortDirection: resolved.sortDirection,
    foldersFirst: resolved.foldersFirst,
  };
}
