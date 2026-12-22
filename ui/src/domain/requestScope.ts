import type { DrivePortError } from "./drive";

export interface AppendRequestState {
  inFlight: unknown | null;
  nextCursor: string | null;
  paginationStatus: string;
  error: DrivePortError | null;
  seenCursors: string[];
  requestEpoch: number;
}

export function duplicateCursorError(): DrivePortError {
  return { code: "duplicate_cursor", messageKey: "drive.duplicate_cursor", retry: "none" };
}

function canBeginAppend(
  state: AppendRequestState,
  retry: boolean,
): state is AppendRequestState & { nextCursor: string } {
  if (state.inFlight !== null || state.nextCursor === null) {
    return false;
  }
  return retry
    ? state.paginationStatus === "append_error" && state.error?.retry === "manual"
    : state.paginationStatus === "has_more";
}

function stoppedDuplicateCursorState<State extends AppendRequestState>(state: State): State {
  return {
    ...state,
    nextCursor: null,
    paginationStatus: "stopped_duplicate_cursor",
    error: duplicateCursorError(),
  } as State;
}

/** Shared load-more gate and append-scope transition for Files and Trash lists. */
// reuse-ignore: pure reducer transition with request scopes and epochs; useCursorPagination is a hook that owns its own state
export function beginAppendRequest<State extends AppendRequestState>(
  state: State,
  retry: boolean,
  buildScope: (state: State, epoch: number, cursor: string) => NonNullable<State["inFlight"]>,
): State {
  if (!canBeginAppend(state, retry)) {
    return state;
  }
  const cursor = state.nextCursor;
  if (state.seenCursors.includes(cursor)) {
    return stoppedDuplicateCursorState(state);
  }
  const nextEpoch = state.requestEpoch + 1;
  return {
    ...state,
    requestEpoch: nextEpoch,
    inFlight: buildScope(state, nextEpoch, cursor),
    paginationStatus: "loading_more",
    error: null,
  } as State;
}

export function appendSeenCursor(seenCursors: string[], cursor: string | undefined): string[] {
  return cursor && !seenCursors.includes(cursor) ? [...seenCursors, cursor] : seenCursors;
}

export function isDuplicateCursor(nextCursor: string | null, seenCursors: readonly string[]): boolean {
  return nextCursor !== null && seenCursors.includes(nextCursor);
}

export interface InitialFailureShape {
  items: readonly unknown[];
  selectedIds: string[];
  selectionAnchorId: string | null;
  inFlight: unknown | null;
  nextCursor: string | null;
  error: DrivePortError | null;
}

/** Clears the visible list when the first page cannot be parsed or fails. */
export function failedInitialRequestState<State extends InitialFailureShape>(
  state: State,
  error: DrivePortError,
): State {
  return {
    ...state,
    inFlight: null,
    items: [],
    selectedIds: [],
    selectionAnchorId: null,
    nextCursor: null,
    loadStatus: "error",
    paginationStatus: "idle",
    error,
  } as State;
}

export interface AppendFailureShape {
  inFlight: unknown | null;
  nextCursor: string | null;
  paginationStatus: string;
  error: DrivePortError | null;
}

/** Keeps the loaded rows and reports an append failure unless the cursor is dead. */
export function failedAppendRequestState<State extends AppendFailureShape>(
  state: State,
  error: DrivePortError,
  reload: boolean,
): State {
  return {
    ...state,
    inFlight: null,
    paginationStatus: reload ? "reload_required" : "append_error",
    nextCursor: reload ? null : state.nextCursor,
    error,
  } as State;
}
