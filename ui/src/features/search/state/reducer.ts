import { parseDrivePortError } from "../../files";
import type { DrivePortError } from "../../files";
import { applyPendingOverlay, dropResolvedUnknown, EMPTY_PENDING_OVERLAY } from "../../../domain/pendingOverlay";
import type {
  SearchCoverage,
  SearchFilter,
  SearchHit,
  SearchPageState,
  SearchQueryResult,
  SearchRequest,
} from "./types";

const SOURCES = new Set(["none", "local", "server"]);
const COMPLETENESS = new Set(["none", "complete", "partial"]);
const REASONS = new Set(["limit"]);
const CATEGORIES = new Set(["folder", "video", "image", "audio", "doc", "archive", "other"]);
const PAGINATION_LIMIT_CODES = ["search_cursor_expired", "session_changed", "invalid_input"];
const SEARCH_COLLECTION = { parentId: "__search_results__", facet: null } as const;

function projectPending(state: SearchPageState, authoritative: readonly SearchHit[]) {
  const pendingOverlay = dropResolvedUnknown(state.pendingOverlay, authoritative, SEARCH_COLLECTION);
  return {
    pendingOverlay,
    items: applyPendingOverlay(authoritative, pendingOverlay, SEARCH_COLLECTION) as SearchHit[],
  };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseCoverage(raw: unknown): SearchCoverage | null {
  if (!isRecord(raw) || typeof raw.source !== "string" || typeof raw.completeness !== "string") {
    return null;
  }
  if (!SOURCES.has(raw.source) || !COMPLETENESS.has(raw.completeness)) return null;
  if (raw.reason !== null && (typeof raw.reason !== "string" || !REASONS.has(raw.reason))) return null;
  return {
    source: raw.source as SearchCoverage["source"],
    completeness: raw.completeness as SearchCoverage["completeness"],
    reason: (raw.reason ?? null) as SearchCoverage["reason"],
  };
}

function parseHit(raw: unknown): SearchHit | null {
  if (!isRecord(raw)) return null;
  if (
    typeof raw.id !== "string" || !raw.id.trim()
    || typeof raw.name !== "string"
    || (raw.kind !== "folder" && raw.kind !== "file")
    || typeof raw.category !== "string" || !CATEGORIES.has(raw.category)
    || typeof raw.locationLabel !== "string"
    || typeof raw.starred !== "boolean"
    || (raw.parentId !== null && typeof raw.parentId !== "string")
    || (raw.modifiedAt !== null && typeof raw.modifiedAt !== "string")
    || !Array.isArray(raw.matchedRanges)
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
  const matchedRanges: SearchHit["matchedRanges"] = [];
  for (const range of raw.matchedRanges) {
    if (
      !isRecord(range) || typeof range.start !== "number" || typeof range.end !== "number"
      || !Number.isSafeInteger(range.start) || !Number.isSafeInteger(range.end)
      || range.start < 0 || range.end < range.start
    ) {
      return null;
    }
    matchedRanges.push({ start: range.start, end: range.end });
  }
  return {
    id: raw.id,
    name: raw.name,
    kind: raw.kind,
    category: raw.category as SearchHit["category"],
    sizeBytes,
    modifiedAt: (raw.modifiedAt ?? null) as string | null,
    starred: raw.starred,
    parentId: (raw.parentId ?? null) as string | null,
    locationLabel: raw.locationLabel,
    matchedRanges,
  };
}

export function parseSearchResult(raw: unknown): SearchQueryResult | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) return null;
  if (raw.nextCursor !== null && (typeof raw.nextCursor !== "string" || !raw.nextCursor.trim())) {
    return null;
  }
  if (raw.sortApplied !== undefined && typeof raw.sortApplied !== "boolean") {
    return null;
  }
  const coverage = parseCoverage(raw.coverage);
  if (!coverage) return null;
  const items: SearchHit[] = [];
  for (const value of raw.items) {
    const hit = parseHit(value);
    if (!hit) return null;
    items.push(hit);
  }
  return {
    items,
    nextCursor: raw.nextCursor,
    coverage,
    sortApplied: typeof raw.sortApplied === "boolean" ? raw.sortApplied : true,
  };
}

export function parseSearchPortError(raw: unknown): DrivePortError {
  return parseDrivePortError(raw);
}

function dedupe(existing: readonly SearchHit[], incoming: readonly SearchHit[]): SearchHit[] {
  const seen = new Set(existing.map((hit) => hit.id));
  const result = [...existing];
  for (const hit of incoming) {
    if (!seen.has(hit.id)) {
      seen.add(hit.id);
      result.push(hit);
    }
  }
  return result;
}

export function createSearchState(sessionId: string): SearchPageState {
  return {
    sessionId,
    keyword: "",
    filter: null,
    epoch: 0,
    request: null,
    items: [],
    pendingOverlay: EMPTY_PENDING_OVERLAY as import("../../../domain/pendingOverlay").PendingOverlay<SearchHit>,
    selectedIds: [],
    selectionAnchorId: null,
    seenCursors: [],
    nextCursor: null,
    loadStatus: "idle",
    paginationStatus: "idle",
    coverage: { source: "none", completeness: "none", reason: null },
    sortApplied: true,
    error: null,
  } as SearchPageState;
}

/** New query: epoch fence drops old pages, selection and cursors (M7-AC-06). */
export function beginSearch(
  state: SearchPageState,
  next: { keyword: string; filter: SearchFilter | null },
): SearchPageState {
  const epoch = state.epoch + 1;
  const request: SearchRequest = {
    keyword: next.keyword,
    filter: next.filter,
    epoch,
    cursor: undefined,
    kind: "initial",
  };
  return {
    ...state,
    keyword: next.keyword,
    filter: next.filter,
    epoch,
    request,
        items: [],
    selectedIds: [],
    selectionAnchorId: null,
    seenCursors: [],
    nextCursor: null,
    loadStatus: "loading",
    paginationStatus: "idle",
    coverage: { source: "none", completeness: "none", reason: null },
    sortApplied: true,
    error: null,
  };
}

export function beginLoadMore(state: SearchPageState, retry = false): SearchPageState {
  if (
    state.request !== null
    || state.nextCursor === null
    || (retry
      ? state.paginationStatus !== "append_error" || state.error?.retry !== "manual"
      : state.paginationStatus !== "has_more")
  ) {
    return state;
  }
  const cursor = state.nextCursor;
  if (state.seenCursors.includes(cursor)) {
    return {
      ...state,
      nextCursor: null,
      paginationStatus: "stopped_duplicate_cursor",
      error: { code: "duplicate_cursor", messageKey: "search.duplicate_cursor", retry: "none" },
    };
  }
  const epoch = state.epoch + 1;
  return {
    ...state,
    epoch,
    request: {
      keyword: state.keyword,
      filter: state.filter,
      epoch,
      cursor,
      kind: "append",
    },
    paginationStatus: "loading_more",
    error: null,
  };
}

export function beginRetryInitial(state: SearchPageState): SearchPageState {
  return beginSearch(state, { keyword: state.keyword, filter: state.filter });
}

export function isMatchingSearchRequest(state: SearchPageState, request: SearchRequest): boolean {
  return (
    state.request !== null
    && state.epoch === request.epoch
    && state.request.keyword === request.keyword
    && state.request.filter === request.filter
    && state.request.cursor === request.cursor
    && state.request.kind === request.kind
  );
}

export type SearchOutcome =
  | { ok: true; data: unknown }
  | { ok: false; error: unknown };

export function settleSearch(
  state: SearchPageState,
  request: SearchRequest,
  outcome: SearchOutcome,
): { state: SearchPageState; notifySessionChanged: boolean } {
  if (!isMatchingSearchRequest(state, request)) {
    return { state, notifySessionChanged: false };
  }
  const parsed = outcome.ok ? parseSearchResult(outcome.data) : null;
  if (!parsed) {
    const parsedError: DrivePortError = outcome.ok
      ? { code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none" }
      : parseSearchPortError(outcome.error);
    const reload = PAGINATION_LIMIT_CODES.includes(parsedError.code);
    if (request.kind === "initial") {
      return {
        state: {
          ...state,
          request: null,
          items: [],
          selectedIds: [],
          selectionAnchorId: null,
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
        request: null,
        paginationStatus: reload ? "reload_required" : "append_error",
        nextCursor: reload ? null : state.nextCursor,
        error: {
          ...parsedError,
          messageKey: parsedError.messageKey === "search.load_failed" ? "search.append_failed" : parsedError.messageKey,
        },
      },
      notifySessionChanged: parsedError.code === "session_changed",
    };
  }
  if (request.kind === "initial") {
    const projected = projectPending(state, dedupe([], parsed.items));
    const items = projected.items;
    return {
      state: {
        ...state,
        request: null, ...projected,
        items,
        selectedIds: [],
        selectionAnchorId: null,
        seenCursors: [],
        nextCursor: parsed.nextCursor,
        coverage: parsed.coverage,
        sortApplied: parsed.sortApplied ?? true,
        loadStatus: items.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
      },
      notifySessionChanged: false,
    };
  }
  const seenCursors = request.cursor && !state.seenCursors.includes(request.cursor)
    ? [...state.seenCursors, request.cursor]
    : state.seenCursors;
  const projected = projectPending(state, dedupe(state.items, parsed.items));
  const merged = projected.items;
  if (parsed.nextCursor !== null && seenCursors.includes(parsed.nextCursor)) {
    return {
      state: {
        ...state,
        request: null, ...projected,
        items: merged,
        seenCursors,
        nextCursor: null,
        paginationStatus: "stopped_duplicate_cursor",
        error: { code: "duplicate_cursor", messageKey: "search.duplicate_cursor", retry: "none" },
      },
      notifySessionChanged: false,
    };
  }
  return {
    state: {
      ...state,
      request: null, ...projected,
      items: merged,
      loadStatus: merged.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
      coverage: parsed.coverage,
      sortApplied: parsed.sortApplied ?? true,
      seenCursors,
      nextCursor: parsed.nextCursor,
      paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
      error: null,
    },
    notifySessionChanged: false,
  };
}

export function selectSearchHit(state: SearchPageState, hitId: string, modifiers: { additive: boolean; range: boolean }): SearchPageState {
  const target = state.items.findIndex((hit) => hit.id === hitId);
  if (target < 0) return state;
  const anchor = state.selectionAnchorId === null ? -1 : state.items.findIndex((hit) => hit.id === state.selectionAnchorId);
  if (modifiers.range && anchor >= 0) {
    const ids = state.items.slice(Math.min(anchor, target), Math.max(anchor, target) + 1).map((hit) => hit.id);
    return { ...state, selectedIds: modifiers.additive ? [...new Set([...state.selectedIds, ...ids])] : ids };
  }
  if (!modifiers.additive) return { ...state, selectedIds: [hitId], selectionAnchorId: hitId };
  return { ...state, selectedIds: state.selectedIds.includes(hitId) ? state.selectedIds.filter((id) => id !== hitId) : [...state.selectedIds, hitId], selectionAnchorId: hitId };
}

/** Split a name at the hit ranges for <mark> rendering. Backend offsets are
 * UTF-16 code units, which JS string indices already use; text order and
 * content are never changed (M7-AC-06). */
export function highlightSegments(
  name: string,
  ranges: SearchHit["matchedRanges"],
): { text: string; matched: boolean }[] {
  if (ranges.length === 0) return [{ text: name, matched: false }];
  const segments: { text: string; matched: boolean }[] = [];
  let cursor = 0;
  for (const range of ranges) {
    const start = Math.max(cursor, Math.min(range.start, name.length));
    const end = Math.max(start, Math.min(range.end, name.length));
    if (start > cursor) segments.push({ text: name.slice(cursor, start), matched: false });
    if (end > start) segments.push({ text: name.slice(start, end), matched: true });
    cursor = Math.max(cursor, end);
  }
  if (cursor < name.length) segments.push({ text: name.slice(cursor), matched: false });
  return segments.length > 0 ? segments : [{ text: name, matched: false }];
}
