import type {
  SubtitleAiParts,
  SubtitleAiRequest,
  SubtitleAiRun,
  SubtitleAiState,
} from "./types";

const ACTIVE_STATUSES: ReadonlySet<SubtitleAiRun["status"]> = new Set([
  "queued", "listening", "translating", "waiting", "uploading",
]);

export function activeRun(state: SubtitleAiState | null): SubtitleAiRun | null {
  return state?.run && ACTIVE_STATUSES.has(state.run.status) ? state.run : null;
}

/** 「选择已有的模型…」 helps while a model is missing; the engine always comes from the app. */
export function lacksModel(parts: SubtitleAiParts): boolean {
  return parts.items.some((item) => item.id !== "engine" && !item.present);
}

/**
 * UX-01: what a press shows before the backend answers. `seen` tells that a
 * message of the backend already carries the press, so the guess can go.
 */
export interface OptimisticPress {
  apply(state: SubtitleAiState): SubtitleAiState;
  seen(state: SubtitleAiState): boolean;
}

function runChanged(before: SubtitleAiRun | null, now: SubtitleAiRun | null): boolean {
  return now !== null && (now.runId !== before?.runId || now.status !== before.status);
}

export function startPress(before: SubtitleAiRun | null, request: SubtitleAiRequest): OptimisticPress {
  const kept = before?.status !== "done" && before?.targetLang === request.targetLang ? before : null;
  return {
    apply: (state) => ({
      ...state,
      run: {
        runId: kept?.runId ?? "",
        status: "listening",
        sourceLang: request.sourceLang,
        targetLang: request.targetLang,
        doneUntilMs: kept?.doneUntilMs ?? 0,
        percent: kept?.percent ?? 0,
        slow: false,
        fileName: null,
        error: null,
      },
    }),
    seen: (state) => runChanged(before, state.run),
  };
}

export function retryPress(before: SubtitleAiRun): OptimisticPress {
  return {
    apply: (state) => ({ ...state, run: { ...before, status: "uploading", error: null } }),
    seen: (state) => runChanged(before, state.run),
  };
}

export const STOP_PRESS: OptimisticPress = {
  apply: (state) => (state.run ? { ...state, run: { ...state.run, status: "stopped" } } : state),
  seen: (state) => activeRun(state) === null,
};

export function downloadPress(before: SubtitleAiParts, folder: string): OptimisticPress {
  return {
    apply: (state) => ({
      ...state,
      parts: {
        ...state.parts,
        status: "downloading",
        folder,
        doneBytes: state.parts.totalBytes - state.parts.missingBytes,
        error: null,
      },
    }),
    seen: (state) => state.parts.status !== before.status,
  };
}

export const CANCEL_DOWNLOAD_PRESS: OptimisticPress = {
  apply: (state) => ({ ...state, parts: { ...state.parts, status: "missing", error: null } }),
  seen: (state) => state.parts.status !== "downloading",
};

export interface SubtitleAiStore {
  /** The video the state belongs to. */
  entryId: string | null;
  server: SubtitleAiState | null;
  press: { id: number; optimistic: OptimisticPress; answered: boolean } | null;
}

export type SubtitleAiAction =
  | { type: "message"; entryId: string; state: SubtitleAiState }
  | { type: "press"; id: number; optimistic: OptimisticPress }
  | { type: "answered" | "refused"; id: number };

export const EMPTY_STORE: SubtitleAiStore = { entryId: null, server: null, press: null };

export function subtitleAiReducer(store: SubtitleAiStore, action: SubtitleAiAction): SubtitleAiStore {
  switch (action.type) {
    case "message": {
      const sameVideo = store.entryId === action.entryId;
      const press = sameVideo ? store.press : null;
      return {
        entryId: action.entryId,
        server: action.state,
        press: press && (press.answered || press.optimistic.seen(action.state)) ? null : press,
      };
    }
    case "press":
      return { ...store, press: { id: action.id, optimistic: action.optimistic, answered: false } };
    case "answered":
      return store.press?.id === action.id ? { ...store, press: { ...store.press, answered: true } } : store;
    case "refused":
      return store.press?.id === action.id ? { ...store, press: null } : store;
  }
}

/** What the page shows for this video: the backend's state with an open press on top. */
export function visibleState(store: SubtitleAiStore, entryId: string | null): SubtitleAiState | null {
  if (!store.server || store.entryId !== entryId) return null;
  return store.press ? store.press.optimistic.apply(store.server) : store.server;
}
