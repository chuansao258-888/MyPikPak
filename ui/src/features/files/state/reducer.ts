import type { BreadcrumbItem, CollectionViewMode } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { DEFAULT_QUERY } from "./types";
import type {
  DriveCategory,
  DriveFacet,
  DriveEntryDetail,
  DrivePreviewChild,
  DriveQueryOptions,
  DriveEntry,
  DriveListOutput,
  DrivePortError,
  FilesState,
  RequestScope,
} from "./types";

const VALID_CATEGORIES = new Set<DriveCategory>([
  "folder",
  "video",
  "image",
  "audio",
  "doc",
  "archive",
  "other",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function parseDrivePortError(raw: unknown): DrivePortError {
  if (!isRecord(raw)) {
    return {
      code: "drive_error",
      messageKey: "drive.load_failed",
      retry: "manual",
    };
  }
  const code = typeof raw.code === "string" && raw.code.length > 0 ? raw.code : "drive_error";
  const messageKey =
    typeof raw.messageKey === "string" && raw.messageKey.length > 0
      ? raw.messageKey
      : "drive.load_failed";
  const retry =
    raw.retry === "none" || raw.retry === "manual" || raw.retry === "reconcile"
      ? raw.retry
      : "manual";
  const operationId = typeof raw.operationId === "string" ? raw.operationId : undefined;
  return operationId ? { code, messageKey, retry, operationId } : { code, messageKey, retry };
}

function parsePreviewChildren(raw: unknown): DrivePreviewChild[] | undefined {
  if (!Array.isArray(raw)) {
    return undefined;
  }
  const result: DrivePreviewChild[] = [];
  for (const item of raw) {
    if (!isRecord(item)) {
      continue;
    }
    if (
      typeof item.id !== "string" ||
      item.id.trim().length === 0 ||
      typeof item.category !== "string" ||
      !VALID_CATEGORIES.has(item.category as DriveCategory)
    ) {
      continue;
    }
    let modifiedAt: string | null;
    if (item.modifiedAt === undefined || item.modifiedAt === null) {
      modifiedAt = null;
    } else if (typeof item.modifiedAt === "string") {
      modifiedAt = item.modifiedAt;
    } else {
      continue;
    }
    result.push({
      id: item.id,
      category: item.category as DriveCategory,
      modifiedAt,
    });
    if (result.length >= 3) {
      break;
    }
  }
  return result.length > 0 ? result : undefined;
}

function parseDriveEntry(raw: unknown): DriveEntry | null {
  if (!isRecord(raw)) {
    return null;
  }
  if (
    typeof raw.id !== "string" ||
    raw.id.trim().length === 0 ||
    typeof raw.name !== "string" ||
    (raw.kind !== "folder" && raw.kind !== "file") ||
    typeof raw.category !== "string" ||
    !VALID_CATEGORIES.has(raw.category as DriveCategory) ||
    typeof raw.starred !== "boolean"
  ) {
    return null;
  }

  let sizeBytes: number | null;
  if (raw.sizeBytes === null) {
    sizeBytes = null;
  } else if (typeof raw.sizeBytes === "number" && Number.isSafeInteger(raw.sizeBytes) && raw.sizeBytes >= 0) {
    sizeBytes = raw.sizeBytes;
  } else {
    return null;
  }

  let modifiedAt: string | null;
  if (raw.modifiedAt === null) {
    modifiedAt = null;
  } else if (typeof raw.modifiedAt === "string") {
    modifiedAt = raw.modifiedAt;
  } else {
    return null;
  }

  const previewChildren = parsePreviewChildren(raw.previewChildren);

  return {
    id: raw.id,
    name: raw.name,
    kind: raw.kind,
    category: raw.category as DriveCategory,
    sizeBytes,
    modifiedAt,
    starred: raw.starred,
    ...(previewChildren ? { previewChildren } : {}),
  };
}

export function parseDriveListOutput(raw: unknown): DriveListOutput | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) {
    return null;
  }
  if (raw.nextCursor !== null && typeof raw.nextCursor !== "string") {
    return null;
  }
  if (typeof raw.nextCursor === "string" && raw.nextCursor.trim().length === 0) {
    return null;
  }

  const parsedItems: DriveEntry[] = [];
  for (const item of raw.items) {
    const entry = parseDriveEntry(item);
    if (!entry) {
      return null;
    }
    parsedItems.push(entry);
  }

  return {
    items: parsedItems,
    nextCursor: raw.nextCursor,
  };
}

export function parseDriveDetail(raw: unknown): DriveEntryDetail | null {
  if (!isRecord(raw) || !Array.isArray(raw.locationPath)) return null;
  const entry = parseDriveEntry(raw);
  if (!entry || (raw.createdAt !== null && typeof raw.createdAt !== "string")) return null;
  const locationPath: BreadcrumbItem[] = [];
  for (const [index, crumb] of raw.locationPath.entries()) {
    if (!isRecord(crumb) || typeof crumb.name !== "string") return null;
    if (index === 0 ? crumb.id !== null : typeof crumb.id !== "string" || !crumb.id.trim()) return null;
    locationPath.push({ id: crumb.id as string | null, name: crumb.name });
  }
  if (locationPath.length === 0) return null;
  let folderStats = null;
  if (raw.folderStats !== null) {
    if (!isRecord(raw.folderStats)) return null;
    const { folderCount, fileCount, totalSizeBytes, partial } = raw.folderStats;
    if (typeof folderCount !== "number" || typeof fileCount !== "number"
      || !Number.isSafeInteger(folderCount) || !Number.isSafeInteger(fileCount)
      || folderCount < 0 || fileCount < 0) return null;
    const resolvedSize = totalSizeBytes === undefined ? 0 : totalSizeBytes;
    if (typeof resolvedSize !== "number" || !Number.isSafeInteger(resolvedSize) || resolvedSize < 0) return null;
    if (partial !== undefined && typeof partial !== "boolean") return null;
    folderStats = { folderCount, fileCount, totalSizeBytes: resolvedSize, partial: Boolean(partial) };
  }
  if (raw.addSource !== undefined && raw.addSource !== null && typeof raw.addSource !== "string") return null;
  if (raw.sourceLink !== undefined && raw.sourceLink !== null && typeof raw.sourceLink !== "string") return null;
  return {
    ...entry,
    locationPath,
    createdAt: raw.createdAt,
    folderStats,
    addSource: typeof raw.addSource === "string" ? raw.addSource : null,
    sourceLink: typeof raw.sourceLink === "string" ? raw.sourceLink : null,
  };
}

function categoryRank(category: DriveEntry["category"]): number {
  switch (category) {
    case "folder": return 0;
    case "video": return 1;
    case "image": return 2;
    case "audio": return 3;
    case "doc": return 4;
    case "archive": return 5;
    case "other": return 6;
  }
}

function naturalCaseInsensitiveCmp(left: string, right: string): number {
  const a = left.toLowerCase();
  const b = right.toLowerCase();
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const da = a.charCodeAt(i) >= 48 && a.charCodeAt(i) <= 57;
    const db = b.charCodeAt(j) >= 48 && b.charCodeAt(j) <= 57;
    if (da && db) {
      let iEnd = i;
      while (iEnd < a.length && a.charCodeAt(iEnd) >= 48 && a.charCodeAt(iEnd) <= 57) iEnd += 1;
      let jEnd = j;
      while (jEnd < b.length && b.charCodeAt(jEnd) >= 48 && b.charCodeAt(jEnd) <= 57) jEnd += 1;
      const na = a.slice(i, iEnd).replace(/^0+/, "") || "0";
      const nb = b.slice(j, jEnd).replace(/^0+/, "") || "0";
      if (na.length !== nb.length) return na.length - nb.length;
      if (na !== nb) return na < nb ? -1 : 1;
      i = iEnd;
      j = jEnd;
    } else {
      if (a[i] !== b[j]) return a[i]! < b[j]! ? -1 : 1;
      i += 1;
      j += 1;
    }
  }
  return a.length - b.length;
}

function cmpNullable<T extends string | number>(a: T | null, b: T | null): number {
  if (a === b) return 0;
  if (a === null) return -1;
  if (b === null) return 1;
  return a < b ? -1 : 1;
}

function sortDriveEntries(entries: DriveEntry[], query: DriveQueryOptions): DriveEntry[] {
  return [...entries].sort((left, right) => {
    if (query.foldersFirst && left.kind !== right.kind) {
      return left.kind === "folder" ? -1 : 1;
    }
    let ord = 0;
    if (query.sortField === "name") ord = naturalCaseInsensitiveCmp(left.name, right.name);
    else if (query.sortField === "modifiedAt") ord = cmpNullable(left.modifiedAt, right.modifiedAt);
    else ord = cmpNullable(left.sizeBytes, right.sizeBytes);
    if (query.sortDirection === "desc") ord = -ord;
    if (ord !== 0) return ord;
    const cat = categoryRank(left.category) - categoryRank(right.category);
    if (cat !== 0) return cat;
    const byName = naturalCaseInsensitiveCmp(left.name, right.name);
    if (byName !== 0) return byName;
    return left.id < right.id ? -1 : left.id > right.id ? 1 : 0;
  });
}

function dedupeEntries(existing: readonly DriveEntry[], incoming: readonly DriveEntry[]): DriveEntry[] {
  const incomingById = new Map(incoming.map((item) => [item.id, item]));
  const seen = new Set(existing.map((item) => item.id));
  const result = existing.map((item) => incomingById.get(item.id) ?? item);
  for (const item of incoming) {
    if (!seen.has(item.id)) {
      seen.add(item.id);
      result.push(item);
    }
  }
  return result;
}

const LOCAL_RECONCILE_CURSOR_PREFIX = "lr1:";

function samePreviewChildren(
  a?: readonly DrivePreviewChild[],
  b?: readonly DrivePreviewChild[],
): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  return a.every((item, idx) => {
    const other = b[idx]!;
    return item.id === other.id && item.category === other.category && (item.modifiedAt ?? null) === (other.modifiedAt ?? null);
  });
}

function reconcileEntries(existing: readonly DriveEntry[], incoming: readonly DriveEntry[]): DriveEntry[] {
  const previous = new Map(existing.map((item) => [item.id, item]));
  return dedupeEntries([], incoming).map((item) => {
    const old = previous.get(item.id);
    return old
      && old.name === item.name && old.kind === item.kind && old.category === item.category
      && old.sizeBytes === item.sizeBytes && old.modifiedAt === item.modifiedAt && old.starred === item.starred
      && samePreviewChildren(old.previewChildren, item.previewChildren)
      ? old
      : item;
  });
}

export function createInitialFilesState(sessionId: string, facet: DriveFacet | null = null): FilesState {
  const scope: RequestScope = {
    sessionId,
    parentId: null,
    facet,
    epoch: 1,
    cursor: undefined,
    kind: "initial",
    query: DEFAULT_QUERY,
  };
  return {
    sessionId,
    parentId: null,
    facet,
    breadcrumbs: facet ? [{ id: null, name: facetTitle(facet) }] : [{ id: null, name: zhCN.files.rootAncestor }],
    viewMode: "grid",
    query: DEFAULT_QUERY,
    collectionEpoch: 1,
    items: [],
    selectedIds: [],
    requestEpoch: 1,
    inFlight: scope,
    seenCursors: [],
    nextCursor: null,
    loadStatus: "loading",
    paginationStatus: "idle",
    error: null,
  };
}

export function facetTitle(facet: DriveFacet): string {
  return facet === "recent" ? zhCN.shell.navRecent : zhCN.shell.navStarred;
}

export function isMatchingRequestScope(state: FilesState, scope: RequestScope): boolean {
  return (
    state.inFlight !== null &&
    state.sessionId === scope.sessionId &&
    state.parentId === scope.parentId &&
    (state.facet ?? null) === (scope.facet ?? null) &&
    state.requestEpoch === scope.epoch &&
    state.inFlight.cursor === scope.cursor &&
    state.inFlight.kind === scope.kind
  );
}

export function beginDirectoryNavigation(
  state: FilesState,
  target: { parentId: string | null; breadcrumbs: BreadcrumbItem[] },
): FilesState {
  return beginRetryInitial({
    ...state,
    ...target,
    query: { ...state.query, filterCategory: "all" },
  });
}

export function changeDriveQuery(state: FilesState, patch: Partial<DriveQueryOptions>): FilesState {
  if (Object.entries(patch).every(([key, value]) => state.query[key as keyof DriveQueryOptions] === value)) {
    return state;
  }
  return beginRetryInitial({ ...state, query: { ...state.query, ...patch } });
}

export function beginRetryInitial(state: FilesState): FilesState {
  const nextEpoch = state.requestEpoch + 1;
  const scope: RequestScope = {
    sessionId: state.sessionId,
    parentId: state.parentId,
    facet: state.facet,
    epoch: nextEpoch,
    cursor: undefined,
    kind: "initial",
    query: state.query,
  };
  return {
    ...state,
    items: [],
    selectedIds: [],
    requestEpoch: nextEpoch,
    collectionEpoch: nextEpoch,
    inFlight: scope,
    seenCursors: [],
    nextCursor: null,
    loadStatus: "loading",
    paginationStatus: "idle",
    error: null,
  };
}

export function beginLoadMore(state: FilesState, retry = false): FilesState {
  if (
    state.inFlight !== null ||
    state.nextCursor === null ||
    (retry ? state.paginationStatus !== "append_error" || state.error?.retry !== "manual" : state.paginationStatus !== "has_more")
  ) {
    return state;
  }

  const cursor = state.nextCursor;
  if (state.seenCursors.includes(cursor)) {
    return {
      ...state,
      nextCursor: null,
      paginationStatus: "stopped_duplicate_cursor",
      error: {
        code: "duplicate_cursor",
        messageKey: "drive.duplicate_cursor",
        retry: "none",
      },
    };
  }

  const nextEpoch = state.requestEpoch + 1;
  const scope: RequestScope = {
    sessionId: state.sessionId,
    parentId: state.parentId,
    facet: state.facet,
    epoch: nextEpoch,
    cursor,
    kind: "append",
    query: state.query,
  };
  return {
    ...state,
    requestEpoch: nextEpoch,
    inFlight: scope,
    paginationStatus: "loading_more",
    error: null,
  };
}

export type FilesOutcome =
  | { ok: true; data: unknown }
  | { ok: false; error: unknown };

export function settleFilesRequest(
  state: FilesState,
  scope: RequestScope,
  outcome: FilesOutcome,
): { state: FilesState; notifySessionChanged: boolean } {
  // FE-01-PR-04 fence: check active scope BEFORE handling ANY success or failure (including session_changed)
  if (!isMatchingRequestScope(state, scope)) {
    return { state, notifySessionChanged: false };
  }

  const parsed = outcome.ok ? parseDriveListOutput(outcome.data) : null;
  if (!parsed) {
    const parsedError: DrivePortError = outcome.ok
      ? { code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none" }
      : parseDrivePortError(outcome.error);
    const reload = ["session_changed", "invalid_input", "drive_pagination_limit"].includes(parsedError.code);
    if (scope.kind === "initial") {
      return {
        state: {
          ...state,
          inFlight: null,
          items: [],
          selectedIds: [],
          nextCursor: null,
          loadStatus: "error",
          paginationStatus: "idle",
          error: parsedError,
        },
        notifySessionChanged: parsedError.code === "session_changed",
      };
    }

    return {
      state: {
        ...state,
        inFlight: null,
        paginationStatus: reload ? "reload_required" : "append_error",
        nextCursor: reload ? null : state.nextCursor,
        error: {
          ...parsedError,
          messageKey:
            parsedError.messageKey === "drive.load_failed"
              ? "drive.append_failed"
              : parsedError.messageKey,
        },
      },
      notifySessionChanged: parsedError.code === "session_changed",
    };
  }

  if (scope.kind === "initial") {
    const deduped = dedupeEntries([], parsed.items);
    return {
      state: {
        ...state,
        inFlight: null,
        items: deduped,
        selectedIds: [],
        seenCursors: [],
        nextCursor: parsed.nextCursor,
        loadStatus: deduped.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
      },
      notifySessionChanged: false,
    };
  }

  const nextSeen =
    scope.cursor && !state.seenCursors.includes(scope.cursor)
      ? [...state.seenCursors, scope.cursor]
      : state.seenCursors;
  if (scope.cursor?.startsWith(LOCAL_RECONCILE_CURSOR_PREFIX) || scope.cursor?.startsWith("ls1:")) {
    const reconciled = reconcileEntries(state.items, parsed.items);
    const liveIds = new Set(reconciled.map((item) => item.id));
    return {
      state: {
        ...state,
        inFlight: null,
        items: reconciled,
        selectedIds: state.selectedIds.filter((id) => liveIds.has(id)),
        seenCursors: nextSeen,
        nextCursor: parsed.nextCursor,
        loadStatus: reconciled.length === 0 ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
      },
      notifySessionChanged: false,
    };
  }
  const merged = sortDriveEntries(dedupeEntries(state.items, parsed.items), state.query);
  const duplicateCursor =
    parsed.nextCursor !== null && nextSeen.includes(parsed.nextCursor);

  if (duplicateCursor) {
    return {
      state: {
        ...state,
        inFlight: null,
        items: merged,
        seenCursors: nextSeen,
        nextCursor: null,
        paginationStatus: "stopped_duplicate_cursor",
        error: {
          code: "duplicate_cursor",
          messageKey: "drive.duplicate_cursor",
          retry: "none",
        },
      },
      notifySessionChanged: false,
    };
  }

  return {
    state: {
      ...state,
      inFlight: null,
      items: merged,
      loadStatus: merged.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
      seenCursors: nextSeen,
      nextCursor: parsed.nextCursor,
      paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
      error: null,
    },
    notifySessionChanged: false,
  };
}

export function setFilesViewMode(state: FilesState, viewMode: CollectionViewMode): FilesState {
  if (state.viewMode === viewMode) {
    return state;
  }
  return {
    ...state,
    viewMode,
  };
}

export function selectFilesEntry(
  state: FilesState,
  entryId: string,
  additive: boolean,
): FilesState {
  if (!state.items.some((item) => item.id === entryId)) {
    return state;
  }
  if (!additive) {
    return {
      ...state,
      selectedIds: [entryId],
    };
  }
  const exists = state.selectedIds.includes(entryId);
  return {
    ...state,
    selectedIds: exists
      ? state.selectedIds.filter((id) => id !== entryId)
      : [...state.selectedIds, entryId],
  };
}

export function toggleSelectAllLoaded(state: FilesState): FilesState {
  if (state.items.length === 0) {
    return state;
  }
  const allSelected =
    state.selectedIds.length === state.items.length &&
    state.items.every((item) => state.selectedIds.includes(item.id));
  return {
    ...state,
    selectedIds: allSelected ? [] : state.items.map((item) => item.id),
  };
}

export function patchFilesEntry(
  state: FilesState,
  entryId: string,
  patch: Partial<Pick<DriveEntry, "name" | "starred">>,
): FilesState {
  if (!state.items.some((item) => item.id === entryId)) {
    return state;
  }
  return {
    ...state,
    items: state.items.map((item) => (item.id === entryId ? { ...item, ...patch } : item)),
  };
}

export function removeFilesEntries(state: FilesState, entryIds: readonly string[]): FilesState {
  if (entryIds.length === 0) {
    return state;
  }
  const removed = new Set(entryIds);
  return {
    ...state,
    items: state.items.filter((item) => !removed.has(item.id)),
    selectedIds: state.selectedIds.filter((id) => !removed.has(id)),
  };
}

/** Applies per-item final names for same-directory moves/copies without dropping entries. */
export function applyFilesFinalNames(
  state: FilesState,
  results: readonly { entryId: string; finalName?: string | null }[],
): FilesState {
  const byId = new Map(results.map((item) => [item.entryId, item.finalName ?? null]));
  if (!state.items.some((item) => byId.has(item.id))) {
    return state;
  }
  return {
    ...state,
    items: state.items.map((item) => {
      const finalName = byId.get(item.id);
      return finalName ? { ...item, name: finalName } : item;
    }),
  };
}
