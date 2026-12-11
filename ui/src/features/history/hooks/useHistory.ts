import { useCallback, useEffect, useRef, useState } from "react";
import { parsePortError } from "../../../domain/portError";
import { selectInList, type ListSelection } from "../../../components/selection/listSelection";
import { zhCN } from "../../../locales/zh-CN";
import type {
  HistoryClearScope,
  HistoryEntry,
  HistoryFilter,
  HistoryListResult,
  HistoryPort,
  HistoryPortError,
  HistoryViewMode,
} from "../state/types";

export interface ClearConfirmState {
  scope: HistoryClearScope;
  entryName?: string;
  token: string | null;
  affectedCount: number | null;
  loadingToken: boolean;
  submitting: boolean;
  notice: string | null;
  origin: HTMLElement | null;
}

/** TOP-PR-7: token-free confirm state for the selected-rows delete. */
export interface DeleteConfirmState {
  entryIds: string[];
  submitting: boolean;
  origin: HTMLElement | null;
}

/// TOP-PR-8: the backend rejects more than 5 000 file ids per request.
export const HISTORY_DELETE_MAX_ENTRIES = 5_000;

export interface UseHistoryOptions {
  port: HistoryPort;
  sessionId: string;
  active?: boolean;
  reloadToken?: number;
  onSessionChanged?: (error: HistoryPortError, expectedSessionId: string) => void;
  onPublishFeedback?: (message: string, icon?: "check" | "alert") => void;
  initialSnapshot?: HistoryListResult | null;
}

function entriesEqual(a: HistoryEntry, b: HistoryEntry): boolean {
  return (
    a.entryId === b.entryId &&
    a.name === b.name &&
    a.category === b.category &&
    a.status === b.status &&
    a.updatedAt === b.updatedAt &&
    a.positionMs === b.positionMs &&
    a.durationMs === b.durationMs &&
    a.thumbnailUrl === b.thumbnailUrl
  );
}

function reconcileHistoryEntries(prev: HistoryEntry[], next: HistoryEntry[]): HistoryEntry[] {
  if (prev.length === 0) return next;
  const prevById = new Map(prev.map((item) => [item.entryId, item]));
  let changed = prev.length !== next.length;
  const merged = next.map((item, idx) => {
    const existing = prevById.get(item.entryId);
    if (existing && entriesEqual(existing, item)) {
      if (prev[idx] !== existing) changed = true;
      return existing;
    }
    changed = true;
    return item;
  });
  return changed ? merged : prev;
}

function videoHistoryEntries(entries: HistoryEntry[]): HistoryEntry[] {
  return entries.filter((entry) => entry.category === "video");
}

export function useHistory({
  port,
  sessionId,
  active = true,
  reloadToken = 0,
  onSessionChanged,
  onPublishFeedback,
  initialSnapshot,
}: UseHistoryOptions) {
  const [entries, setEntries] = useState<HistoryEntry[]>(() => initialSnapshot ? videoHistoryEntries(initialSnapshot.entries) : []);
  const [filter, setFilter] = useState<HistoryFilter>("all");
  const [viewMode, setViewMode] = useState<HistoryViewMode>("list");
  const [loadStatus, setLoadStatus] = useState<"loading" | "ready" | "error">(initialSnapshot ? "ready" : "loading");
  const [error, setError] = useState<HistoryPortError | null>(null);
  const [confirm, setConfirm] = useState<ClearConfirmState | null>(null);
  const [selection, setSelection] = useState<ListSelection>({ selectedIds: [], anchorId: null });
  const [deleteConfirm, setDeleteConfirm] = useState<DeleteConfirmState | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const entryIdsRef = useRef<string[]>([]);
  const selectionRef = useRef<ListSelection>(selection);
  selectionRef.current = selection;
  const deleteSeqRef = useRef(0);
  const [nextCursor, setNextCursor] = useState<HistoryListResult["nextCursor"]>(null);
  const [nextPageToken, setNextPageToken] = useState<HistoryListResult["nextPageToken"]>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [ownerSessionId, setOwnerSessionId] = useState(sessionId);

  const activeSessionIdRef = useRef(sessionId);
  activeSessionIdRef.current = sessionId;
  const activeRef = useRef(active);
  activeRef.current = active;
  const hasLoadedRef = useRef(Boolean(initialSnapshot));
  const pendingInitialLoadRef = useRef(false);
  const prevActiveRef = useRef(active);
  const listSeqRef = useRef(0);
  const tokenSeqRef = useRef(0);
  const clearSeqRef = useRef(0);
  const loadingMoreRef = useRef(false);
  const filterRef = useRef<HistoryFilter>("all");
  filterRef.current = filter;
  const portRef = useRef(port);
  portRef.current = port;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const loadList = useCallback(
    async (
      reqFilter: HistoryFilter,
      reqSessionId: string,
      readViewPrefFirst: boolean,
      options?: { silent?: boolean },
    ) => {
      const seq = ++listSeqRef.current;
      const silent = Boolean(options?.silent) && hasLoadedRef.current;
      if (!silent) {
        setLoadStatus("loading");
        setError(null);
      }
      let snapshotPainted = false;

      try {
        let resolvedFilter: HistoryFilter = reqFilter;
        if (readViewPrefFirst && portRef.current.getView) {
          const pref = await portRef.current
            .getView({ expectedSessionId: reqSessionId })
            .catch(() => null);
          if (
            activeSessionIdRef.current !== reqSessionId ||
            listSeqRef.current !== seq
          ) {
            return;
          }
          if (pref?.viewMode === "list" || pref?.viewMode === "grid") {
            setViewMode(pref.viewMode);
          }
          if (
            pref?.filter === "all" ||
            pref?.filter === "resumable" ||
            pref?.filter === "unavailable"
          ) {
            resolvedFilter = pref.filter;
            setFilter(resolvedFilter);
          }
        }

        if (readViewPrefFirst && portRef.current.snapshot) {
          const snapshot = await portRef.current
            .snapshot({ filter: resolvedFilter, expectedSessionId: reqSessionId })
            .catch(() => null);
          if (activeSessionIdRef.current !== reqSessionId || listSeqRef.current !== seq) return;
          if (snapshot) {
            snapshotPainted = true;
            setOwnerSessionId(reqSessionId);
            setEntries(videoHistoryEntries(snapshot.entries));
            setNextCursor(snapshot.nextCursor ?? null);
            setNextPageToken(snapshot.nextPageToken ?? null);
            hasLoadedRef.current = true;
            setError(null);
            setLoadStatus("ready");
          }
        }

        const result = await portRef.current.list({
          filter: resolvedFilter,
          expectedSessionId: reqSessionId,
        });
        if (
          activeSessionIdRef.current !== reqSessionId ||
          listSeqRef.current !== seq
        ) {
          return;
        }

        if (readViewPrefFirst && !portRef.current.getView && result.view) {
          if (result.view.viewMode === "list" || result.view.viewMode === "grid") {
            setViewMode(result.view.viewMode);
          }
          if (
            result.view.filter === "all" ||
            result.view.filter === "resumable" ||
            result.view.filter === "unavailable"
          ) {
            setFilter(result.view.filter);
          }
        }

        hasLoadedRef.current = true;
        setOwnerSessionId(reqSessionId);
        setEntries((prev) => reconcileHistoryEntries(prev, videoHistoryEntries(result.entries)));
        setNextCursor(result.nextCursor ?? null);
        setNextPageToken(result.nextPageToken ?? null);
        setError(null);
        setLoadStatus("ready");
      } catch (err) {
        if (
          activeSessionIdRef.current !== reqSessionId ||
          listSeqRef.current !== seq
        ) {
          return;
        }
        const parsed = normalizeHistoryError(err);
        if (parsed.code === "session_changed" || parsed.code === "stale_session") {
          onSessionChangedRef.current?.(parsed, reqSessionId);
          return;
        }
        if (!snapshotPainted) setError(parsed);
        if (!silent && !snapshotPainted) {
          setLoadStatus("error");
        }
      }
    },
    [],
  );

  const loadMore = useCallback(async () => {
    const cursor = nextCursor;
    const pageToken = nextPageToken;
    const reqSessionId = activeSessionIdRef.current;
    if ((!cursor && !pageToken) || loadingMoreRef.current || !activeRef.current) return;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    const seq = listSeqRef.current;
    try {
      const result = await portRef.current.list({
        filter: filterRef.current,
        after: cursor,
        pageToken,
        expectedSessionId: reqSessionId,
      });
      if (activeSessionIdRef.current !== reqSessionId || listSeqRef.current !== seq) return;
      if (!result || !Array.isArray(result.entries)) return;
      setEntries((prev) => {
        const byId = new Map(prev.map((entry) => [entry.entryId, entry]));
        for (const entry of videoHistoryEntries(result.entries)) byId.set(entry.entryId, entry);
        return [...byId.values()];
      });
      setNextCursor(result.nextCursor ?? null);
      setNextPageToken(result.nextPageToken ?? null);
    } catch (err) {
      const parsed = normalizeHistoryError(err);
      if (parsed.code === "session_changed" || parsed.code === "stale_session") {
        onSessionChangedRef.current?.(parsed, reqSessionId);
      }
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  }, [nextCursor, nextPageToken]);

  useEffect(() => {
    listSeqRef.current += 1;
    tokenSeqRef.current += 1;
    clearSeqRef.current += 1;
    hasLoadedRef.current = Boolean(initialSnapshot);
    if (initialSnapshot) {
      setEntries(videoHistoryEntries(initialSnapshot.entries));
      setNextCursor(initialSnapshot.nextCursor ?? null);
      setNextPageToken(initialSnapshot.nextPageToken ?? null);
      setLoadStatus("ready");
    } else {
      setEntries([]);
    }
    setOwnerSessionId(sessionId);
    setNextCursor(null);
    setNextPageToken(null);
    setLoadingMore(false);
    loadingMoreRef.current = false;
    setFilter("all");
    setViewMode("list");
    setError(null);
    setConfirm(null);
    setSelection({ selectedIds: [], anchorId: null });
    setDeleteConfirm(null);
    setDeleteError(null);
    deleteSeqRef.current += 1;
    if (activeRef.current && initialSnapshot) {
      pendingInitialLoadRef.current = false;
      void loadList("all", sessionId, false, { silent: true });
    } else if (activeRef.current) {
      pendingInitialLoadRef.current = false;
      void loadList("all", sessionId, true);
    } else {
      pendingInitialLoadRef.current = true;
    }

    return () => {
      listSeqRef.current += 1;
      tokenSeqRef.current += 1;
      clearSeqRef.current += 1;
    };
  }, [sessionId, loadList, initialSnapshot]);

  useEffect(() => {
    const activated = !prevActiveRef.current && active;
    prevActiveRef.current = active;
    if (!activated) return;
    if (pendingInitialLoadRef.current || !hasLoadedRef.current) {
      pendingInitialLoadRef.current = false;
      void loadList(filterRef.current, activeSessionIdRef.current, true);
    } else {
      void loadList(filterRef.current, activeSessionIdRef.current, false, { silent: true });
    }
  }, [active, loadList]);

  const changeFilter = useCallback(
    (nextFilter: HistoryFilter) => {
      if (nextFilter === filter) return;
      const prevFilter = filter;
      const reqSessionId = activeSessionIdRef.current;
      setFilter(nextFilter);
      setSelection({ selectedIds: [], anchorId: null });
      void loadList(nextFilter, reqSessionId, false);
      if (portRef.current.setView) {
        void portRef.current
          .setView({ viewMode, filter: nextFilter, expectedSessionId: reqSessionId })
          .catch(() => {
            if (activeSessionIdRef.current !== reqSessionId) return;
            setFilter(prevFilter);
            void loadList(prevFilter, reqSessionId, false);
            onPublishFeedback?.(zhCN.history.viewSaveFailedNotice, "alert");
          });
      }
    },
    [filter, viewMode, loadList, onPublishFeedback],
  );

  const changeViewMode = useCallback(
    (nextMode: HistoryViewMode) => {
      if (nextMode === viewMode) return;
      const prevMode = viewMode;
      const reqSessionId = activeSessionIdRef.current;
      setViewMode(nextMode);
      if (portRef.current.setView) {
        void portRef.current
          .setView({ viewMode: nextMode, filter, expectedSessionId: reqSessionId })
          .catch(() => {
            if (activeSessionIdRef.current !== reqSessionId) return;
            setViewMode(prevMode);
            onPublishFeedback?.(zhCN.history.viewSaveFailedNotice, "alert");
          });
      }
    },
    [viewMode, filter, onPublishFeedback],
  );

  const retryLoad = useCallback(() => {
    void loadList(filter, activeSessionIdRef.current, false, { silent: hasLoadedRef.current });
  }, [filter, loadList]);

  const lastReloadTokenRef = useRef(reloadToken);
  useEffect(() => {
    if (reloadToken === 0 || reloadToken === lastReloadTokenRef.current) return;
    lastReloadTokenRef.current = reloadToken;
    if (!activeRef.current) return;
    void loadList(filterRef.current, activeSessionIdRef.current, false, { silent: hasLoadedRef.current });
  }, [reloadToken, loadList]);

  const requestClearToken = useCallback(
    async (
      scope: HistoryClearScope,
      reqSessionId: string,
      notice: string | null,
    ) => {
      const seq = ++tokenSeqRef.current;
      try {
        const res = await portRef.current.issueClearToken({
          scope,
          expectedSessionId: reqSessionId,
        });
        if (
          activeSessionIdRef.current !== reqSessionId ||
          tokenSeqRef.current !== seq
        ) {
          return;
        }
        setConfirm((prev) =>
          prev
            ? {
                ...prev,
                token: res.token,
                affectedCount: res.affectedCount,
                loadingToken: false,
                notice,
              }
            : null,
        );
      } catch (err) {
        if (
          activeSessionIdRef.current !== reqSessionId ||
          tokenSeqRef.current !== seq
        ) {
          return;
        }
        const parsed = normalizeHistoryError(err);
        if (parsed.code === "session_changed" || parsed.code === "stale_session") {
          setConfirm(null);
          onSessionChanged?.(parsed, reqSessionId);
          return;
        }
        setConfirm((prev) =>
          prev
            ? {
                ...prev,
                loadingToken: false,
                notice: zhCN.history.clearFailedNotice,
              }
            : null,
        );
      }
    },
    [onSessionChanged],
  );

  const openClearConfirm = useCallback(
    (scope: HistoryClearScope, origin: HTMLElement | null, entryName?: string) => {
      const reqSessionId = activeSessionIdRef.current;
      clearSeqRef.current += 1;
      setConfirm({
        scope,
        entryName,
        token: null,
        affectedCount: null,
        loadingToken: true,
        submitting: false,
        notice: null,
        origin,
      });
      void requestClearToken(scope, reqSessionId, null);
    },
    [requestClearToken],
  );

  const cancelClearConfirm = useCallback(() => {
    tokenSeqRef.current += 1;
    clearSeqRef.current += 1;
    setConfirm(null);
  }, []);

  const submitClearConfirm = useCallback(async () => {
    if (!confirm || !confirm.token || confirm.submitting || confirm.loadingToken) {
      return;
    }
    const reqSessionId = activeSessionIdRef.current;
    const seq = ++clearSeqRef.current;
    const { scope, token } = confirm;
    setConfirm((prev) => (prev ? { ...prev, submitting: true, notice: null } : null));

    try {
      await portRef.current.clear({
        scope,
        token,
        expectedSessionId: reqSessionId,
      });
      if (
        activeSessionIdRef.current !== reqSessionId ||
        clearSeqRef.current !== seq
      ) {
        return;
      }
      if (scope.kind === "all") {
        setEntries([]);
        setNextCursor(null);
        setNextPageToken(null);
      } else {
        setEntries((prev) => prev.filter((entry) => entry.entryId !== scope.entryId));
      }
      setConfirm(null);
      onPublishFeedback?.(
        scope.kind === "all" ? zhCN.history.clearSuccessAll : zhCN.history.clearSuccessItem,
        "check",
      );
    } catch (err) {
      if (
        activeSessionIdRef.current !== reqSessionId ||
        clearSeqRef.current !== seq
      ) {
        return;
      }
      const parsed = normalizeHistoryError(err);
      if (parsed.code === "session_changed" || parsed.code === "stale_session") {
        setConfirm(null);
        onSessionChanged?.(parsed, reqSessionId);
        return;
      }
      if (parsed.code === "confirmation_invalidated") {
        setConfirm((prev) =>
          prev
            ? {
                ...prev,
                token: null,
                loadingToken: true,
                submitting: false,
                notice: zhCN.history.clearInvalidatedNotice,
              }
            : null,
        );
        void requestClearToken(scope, reqSessionId, zhCN.history.clearInvalidatedNotice);
        return;
      }
      setConfirm((prev) =>
        prev
          ? {
              ...prev,
              submitting: false,
              notice: zhCN.history.clearFailedNotice,
            }
          : null,
      );
    }
  }, [confirm, onPublishFeedback, onSessionChanged, requestClearToken]);

  // TOP-R5: the standard selection model over the loaded row order.
  useEffect(() => {
    entryIdsRef.current = entries.map((entry) => entry.entryId);
    const ids = new Set(entryIdsRef.current);
    setSelection((prev) => {
      const kept = prev.selectedIds.filter((id) => ids.has(id));
      const anchorKept = prev.anchorId !== null && ids.has(prev.anchorId);
      if (kept.length === prev.selectedIds.length && anchorKept === (prev.anchorId !== null)) {
        return prev;
      }
      return { selectedIds: kept, anchorId: anchorKept ? prev.anchorId : null };
    });
  }, [entries]);

  const selectHistoryEntry = useCallback((entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    setSelection((prev) => selectInList(entryIdsRef.current, prev, entryId, modifiers));
  }, []);

  const clearHistorySelection = useCallback(() => {
    setSelection({ selectedIds: [], anchorId: null });
  }, []);

  const openDeleteConfirm = useCallback((origin: HTMLElement | null) => {
    const ids = selectionRef.current.selectedIds;
    if (ids.length === 0 || ids.length > HISTORY_DELETE_MAX_ENTRIES) return;
    setDeleteError(null);
    setDeleteConfirm({ entryIds: [...ids], submitting: false, origin });
  }, []);

  const cancelDeleteConfirm = useCallback(() => {
    deleteSeqRef.current += 1;
    setDeleteConfirm(null);
  }, []);

  const submitDeleteConfirm = useCallback(async () => {
    const pending = deleteConfirm;
    const port = portRef.current;
    const deleteEntries = port.deleteEntries?.bind(port);
    if (!pending || pending.submitting || !deleteEntries) return;
    const reqSessionId = activeSessionIdRef.current;
    const seq = ++deleteSeqRef.current;
    const ids = new Set(pending.entryIds);
    setDeleteConfirm((prev) => (prev ? { ...prev, submitting: true } : prev));
    try {
      await deleteEntries({ entryIds: [...ids], expectedSessionId: reqSessionId });
      if (activeSessionIdRef.current !== reqSessionId || deleteSeqRef.current !== seq) return;
      setEntries((prev) => prev.filter((entry) => !ids.has(entry.entryId)));
      setSelection({ selectedIds: [], anchorId: null });
      setDeleteConfirm(null);
      onPublishFeedback?.(zhCN.history.deleteSuccess(ids.size), "check");
    } catch (err) {
      if (activeSessionIdRef.current !== reqSessionId || deleteSeqRef.current !== seq) return;
      const parsed = normalizeHistoryError(err);
      setDeleteConfirm(null);
      setDeleteError(zhCN.history.deleteFailedNotice);
      // TOP-PR-5: only a failure before the first batch (validation, wrong session)
      // keeps the selection; otherwise the refreshed result wins.
      if (parsed.code === "session_changed" || parsed.code === "stale_session") {
        onSessionChangedRef.current?.(parsed, reqSessionId);
        return;
      }
      if (parsed.code === "invalid_input") return;
      setSelection({ selectedIds: [], anchorId: null });
      void loadList(filterRef.current, reqSessionId, false, { silent: true });
    }
  }, [deleteConfirm, onPublishFeedback]);

  return {
    entries: ownerSessionId === sessionId ? entries : [],
    filter,
    viewMode,
    loadStatus: ownerSessionId === sessionId ? loadStatus : "loading",
    error,
    confirm,
    changeFilter,
    changeViewMode,
    retryLoad,
    loadMore,
    hasMore: Boolean(nextCursor || nextPageToken),
    loadingMore,
    openClearConfirm,
    cancelClearConfirm,
    submitClearConfirm,
    selectedIds: selection.selectedIds,
    selectHistoryEntry,
    clearHistorySelection,
    deleteConfirm,
    openDeleteConfirm,
    cancelDeleteConfirm,
    submitDeleteConfirm,
    deleteError,
    dismissDeleteError: () => setDeleteError(null),
  };
}

function normalizeHistoryError(err: unknown): HistoryPortError {
  if (!err || typeof err !== "object" || !("code" in err)) {
    return { code: "storage_failed", messageKey: "history.storage_failed", retry: "manual" };
  }
  const parsed = parsePortError(err, {
    code: "storage_failed",
    messageKey: "history.storage_failed",
  });
  return {
    code: parsed.code,
    messageKey: parsed.messageKey,
    retry: parsed.retry === "reconcile" ? "manual" : parsed.retry,
  };
}
