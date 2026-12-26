import { useCallback, useEffect, useRef } from "react";
import type { TrashPort } from "../../features/trash";

/** ACC-Q01: the sidebar quota re-read is debounced so the server-side figure has settled. */
export const STORAGE_REFRESH_DEBOUNCE_MS = 1500;
/** LUP-B17: finished folders of a large upload ask for the quota at most this often. */
export const FOLDER_QUOTA_REFRESH_MIN_MS = 60_000;

interface UseStorageRefreshOptions {
  load: () => unknown;
  enabled: boolean;
  resetKey: string;
}

/**
 * ACC-Q01: returns a stable notify() that schedules one debounced `load`.
 * Single-flight: a trigger arriving while a request runs causes exactly one
 * follow-up request after that request ends, never more.
 */
export function useStorageRefresh({ load, enabled, resetKey }: UseStorageRefreshOptions) {
  const loadRef = useRef(load);
  loadRef.current = load;
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const timerRef = useRef<number | null>(null);
  const inFlightRef = useRef(false);
  const followUpRef = useRef(false);

  const run = useCallback(() => {
    if (inFlightRef.current) {
      followUpRef.current = true;
      return;
    }
    inFlightRef.current = true;
    followUpRef.current = false;
    void Promise.resolve(loadRef.current()).finally(() => {
      inFlightRef.current = false;
      if (followUpRef.current) run();
    });
  }, []);

  const notify = useCallback(() => {
    if (!enabledRef.current) return;
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null;
      run();
    }, STORAGE_REFRESH_DEBOUNCE_MS);
  }, [run]);

  // A session switch abandons any pending trigger; the new session loads its own summary.
  useEffect(() => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    timerRef.current = null;
    followUpRef.current = false;
  }, [resetKey]);

  useEffect(() => () => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
  }, []);

  return notify;
}

const anySucceeded = (results: { outcome: string }[]) => results.some((item) => item.outcome === "succeeded");

/** ACC-Q01: app-side trash port decorator — notifies once per committed success (partial included). */
export function withStorageQuotaRefresh(port: TrashPort, notify: () => void): TrashPort {
  const { moveToTrash, restore, deletePermanently, empty } = port;
  return {
    ...port,
    ...(moveToTrash ? {
      moveToTrash: async (input) => {
        const results = await moveToTrash(input);
        if (anySucceeded(results)) notify();
        return results;
      },
    } : {}),
    ...(restore ? {
      restore: async (input) => {
        const outcome = await restore(input);
        if (outcome.status === "restored" && anySucceeded(outcome.results)) notify();
        return outcome;
      },
    } : {}),
    ...(deletePermanently ? {
      deletePermanently: async (input) => {
        const outcome = await deletePermanently(input);
        if (anySucceeded(outcome.results)) notify();
        return outcome;
      },
    } : {}),
    ...(empty ? {
      empty: async (input) => {
        const outcome = await empty(input);
        if (outcome.deletedTotalCount > 0) notify();
        return outcome;
      },
    } : {}),
  };
}
