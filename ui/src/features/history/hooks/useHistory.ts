import { useCallback, useEffect, useRef, useState } from "react";
import { useOptionalFeedback } from "../../../components/feedback/FeedbackProvider";
import { parsePortError } from "../../../domain/portError";
import { selectInList, type ListSelection } from "../../../components/selection/listSelection";
import { zhCN } from "../../../locales/zh-CN";
import type {
  HistoryClearScope,
  HistoryCursor,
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

/** TOP-PR-7: token-free confirm state for row/selected-rows delete. */
export interface DeleteConfirmState {
  entryIds: string[];
  entryName?: string;
  submitting: boolean;
  origin: HTMLElement | null;
}

const DELETED_FILTER_TTL_MS = 60_000;

interface PendingDeletedEntry {
  deletedAtMs: number;
  baselineUpdatedAt: string;
  baselineUpdatedAtMs: number;
}

/** Stands for the rows that 清除播放历史 removed without this page ever having loaded them. */
const NOT_LOADED_ROWS = "";

/** A removal that was sent and has no answer yet. */
interface Removal {
  id: number;
  ids: Set<string>;
  /** The list it was taken from, with the rows of the other open removals at their places. */
  before: readonly HistoryEntry[];
  selection: ListSelection;
  filter: HistoryFilter;
  listSeq: number;
  nextCursor: HistoryListResult["nextCursor"];
  nextPageToken: HistoryListResult["nextPageToken"];
}

/** Puts the rows of a removal back where they stood, into the list as it is now. */
function restoreEntries(current: readonly HistoryEntry[], { before, ids }: Pick<Removal, "before" | "ids">): HistoryEntry[] {
  const present = new Set(current.map((entry) => entry.entryId));
  const nextPresent = before.find((entry) => present.has(entry.entryId))?.entryId;
  const atTop: HistoryEntry[] = [];
  const behind = new Map<string, HistoryEntry[]>();
  let place = atTop;
  for (const entry of before) {
    if (present.has(entry.entryId)) behind.set(entry.entryId, place = []);
    else if (ids.has(entry.entryId)) place.push(entry);
  }
  const restored = current.flatMap((entry) => [
    ...(entry.entryId === nextPresent ? atTop : []), entry, ...(behind.get(entry.entryId) ?? []),
  ]);
  return nextPresent === undefined ? [...restored, ...atTop] : restored;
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

function cursorsEqual(a: HistoryCursor | null, b: HistoryCursor | null): boolean {
  if (!a || !b) return !a && !b;
  return a.updatedAt === b.updatedAt && a.entryId === b.entryId;
}

const isPlayedAfter = (entry: HistoryEntry, removed: PendingDeletedEntry): boolean => {
  const playedMs = Date.parse(entry.updatedAt);
  return Number.isFinite(playedMs) && Number.isFinite(removed.baselineUpdatedAtMs)
    ? playedMs > removed.baselineUpdatedAtMs
    : entry.updatedAt > removed.baselineUpdatedAt;
};

export function useHistory({
  port,
  sessionId,
  active = true,
  reloadToken = 0,
  onSessionChanged,
  onPublishFeedback,
  initialSnapshot,
}: UseHistoryOptions) {
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [filter, setFilter] = useState<HistoryFilter>("all");
  const [viewMode, setViewMode] = useState<HistoryViewMode>("list");
  const [loadStatus, setLoadStatus] = useState<"loading" | "ready" | "error">("loading");
  const [error, setError] = useState<HistoryPortError | null>(null);
  const [confirm, setConfirm] = useState<ClearConfirmState | null>(null);
  const [selection, setSelection] = useState<ListSelection>({ selectedIds: [], anchorId: null });
  const [deleteConfirm, setDeleteConfirm] = useState<DeleteConfirmState | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const entryIdsRef = useRef<string[]>([]);
  const entriesRef = useRef<HistoryEntry[]>(entries);
  entriesRef.current = entries;
  const selectionRef = useRef<ListSelection>(selection);
  selectionRef.current = selection;
  // Removals run side by side: each has its own id and is settled by its own answer. A new
  // session empties the map, so the answers of the old one find nothing to settle.
  const removalsRef = useRef(new Map<number, Removal>());
  const removalIdRef = useRef(0);
  // Every 清除播放历史 that has not failed, oldest first: it also covers the removals before it.
  const clearsRef = useRef<Removal[]>([]);
  // CONS-R7: a second click on the button of the same dialog sends nothing.
  const sentConfirmRef = useRef<ClearConfirmState | DeleteConfirmState | null>(null);
  const [nextCursor, setNextCursor] = useState<HistoryListResult["nextCursor"]>(null);
  const [nextPageToken, setNextPageToken] = useState<HistoryListResult["nextPageToken"]>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [loadMoreError, setLoadMoreError] = useState(false);
  const [ownerSessionId, setOwnerSessionId] = useState(sessionId);

  const feedback = useOptionalFeedback();
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);
  const activeSessionIdRef = useRef(sessionId);
  activeSessionIdRef.current = sessionId;
  const activeRef = useRef(active);
  activeRef.current = active;
  const hasLoadedRef = useRef(false);
  // AUD-R11: the prefetched snapshot is an `all`-filter read tagged with its session;
  // it is consumed at most once and never re-applied after manual work.
  const prefetchRef = useRef<{ sessionId: string; snapshot: HistoryListResult } | null>(
    initialSnapshot ? { sessionId, snapshot: initialSnapshot } : null,
  );
  const prefetchConsumedRef = useRef(false);
  const userTouchedRef = useRef(false);
  const pendingInitialLoadRef = useRef(false);
  const prevActiveRef = useRef(active);
  const listSeqRef = useRef(0);
  const tokenSeqRef = useRef(0);
  const loadingMoreRef = useRef(false);
  const filterRef = useRef<HistoryFilter>("all");
  filterRef.current = filter;
  const deletedPendingRef = useRef<Map<string, PendingDeletedEntry>>(new Map());
  const portRef = useRef(port);
  portRef.current = port;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const markDeletedPending = useCallback((ids: Iterable<string>, currentEntries: readonly HistoryEntry[]) => {
    const nowMs = Date.now();
    const byId = new Map(currentEntries.map((entry) => [entry.entryId, entry]));
    for (const id of ids) {
      // The list runs from new to old: a row that was not loaded is older than its first row.
      const existing = id === NOT_LOADED_ROWS ? currentEntries[0] : byId.get(id);
      const baselineUpdatedAt = existing?.updatedAt ?? "";
      deletedPendingRef.current.set(id, {
        deletedAtMs: nowMs,
        baselineUpdatedAt,
        baselineUpdatedAtMs: existing ? Date.parse(existing.updatedAt) : Number.NaN,
      });
    }
  }, []);

  const filterPendingDeleted = useCallback((
    rawEntries: readonly HistoryEntry[],
    options: { reconcileMissing: boolean; hasMore: boolean; filter: HistoryFilter },
  ): HistoryEntry[] => {
    const map = deletedPendingRef.current;
    if (map.size === 0) return [...rawEntries];
    const nowMs = Date.now();
    for (const [id, pending] of map) {
      if (nowMs - pending.deletedAtMs >= DELETED_FILTER_TTL_MS) {
        map.delete(id);
      }
    }
    if (map.size === 0) return [...rawEntries];

    const videos = videoHistoryEntries([...rawEntries]);
    if (options.reconcileMissing && options.filter === "all") {
      const presentIds = new Set(videos.map((entry) => entry.entryId));
      let minPageMs: number | null = null;
      for (const entry of videos) {
        const parsed = Date.parse(entry.updatedAt);
        if (Number.isFinite(parsed) && (minPageMs === null || parsed < minPageMs)) {
          minPageMs = parsed;
        }
      }
      for (const [id, pending] of map) {
        const present = id === NOT_LOADED_ROWS
          ? videos.some((entry) => Date.parse(entry.updatedAt) <= pending.baselineUpdatedAtMs)
          : presentIds.has(id);
        if (present) continue;
        if (!options.hasMore || (Number.isFinite(pending.baselineUpdatedAtMs) && minPageMs !== null && pending.baselineUpdatedAtMs >= minPageMs)) {
          map.delete(id);
        }
      }
    }

    return rawEntries.filter((entry) => {
      const pending = map.get(entry.entryId) ?? map.get(NOT_LOADED_ROWS);
      if (!pending) return true;
      if (isPlayedAfter(entry, pending)) {
        map.delete(entry.entryId);
        return true;
      }
      return false;
    });
  }, []);

  /** Where the list goes on after this page. It runs from new to old, so behind a row that
   *  清除播放历史 hides every further page is hidden too: there it ends and nothing is read in vain. */
  const continueAfter = useCallback((page: HistoryListResult) => {
    const clear = deletedPendingRef.current.get(NOT_LOADED_ROWS);
    const last = page.entries.at(-1);
    const ended = Boolean(clear && last && !isPlayedAfter(last, clear));
    setNextCursor(ended ? null : page.nextCursor ?? null);
    setNextPageToken(ended ? null : page.nextPageToken ?? null);
  }, []);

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
      // AUD-R10: a new page load owns the list; any in-flight append chain is fenced by seq.
      loadingMoreRef.current = false;
      setLoadingMore(false);
      setLoadMoreError(false);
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

        // AUD-R11: only a saved preference matching `all` may consume the prefetch.
        if (readViewPrefFirst && resolvedFilter === "all") {
          const prefetch = prefetchRef.current;
          if (
            prefetch &&
            prefetch.sessionId === reqSessionId &&
            !prefetchConsumedRef.current &&
            !userTouchedRef.current
          ) {
            snapshotPainted = true;
            prefetchConsumedRef.current = true;
            setOwnerSessionId(reqSessionId);
            setEntries(videoHistoryEntries(filterPendingDeleted(prefetch.snapshot.entries, {
              reconcileMissing: false,
              hasMore: Boolean(prefetch.snapshot.nextCursor || prefetch.snapshot.nextPageToken),
              filter: resolvedFilter,
            })));
            continueAfter(prefetch.snapshot);
            hasLoadedRef.current = true;
            setError(null);
            setLoadStatus("ready");
          }
        }

        if (readViewPrefFirst && !snapshotPainted && portRef.current.snapshot) {
          const snapshot = await portRef.current
            .snapshot({ filter: resolvedFilter, expectedSessionId: reqSessionId })
            .catch(() => null);
          if (activeSessionIdRef.current !== reqSessionId || listSeqRef.current !== seq) return;
          if (snapshot) {
            snapshotPainted = true;
            setOwnerSessionId(reqSessionId);
            setEntries(videoHistoryEntries(filterPendingDeleted(snapshot.entries, {
              reconcileMissing: false,
              hasMore: Boolean(snapshot.nextCursor || snapshot.nextPageToken),
              filter: resolvedFilter,
            })));
            continueAfter(snapshot);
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
        prefetchConsumedRef.current = true;
        setOwnerSessionId(reqSessionId);
        const filteredEntries = filterPendingDeleted(result.entries, {
          reconcileMissing: true,
          hasMore: Boolean(result.nextCursor || result.nextPageToken),
          filter: resolvedFilter,
        });
        setEntries((prev) => reconcileHistoryEntries(prev, videoHistoryEntries(filteredEntries)));
        continueAfter(result);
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
        if (!snapshotPainted) {
          setError(parsed);
          // A silent read may have taken the place of a visible one, whose loading state ends here too.
          setLoadStatus((now) => (!silent || now === "loading" ? "error" : now));
        }
      }
    },
    [],
  );

  const loadMore = useCallback(async () => {
    const cursor = nextCursor ?? null;
    const pageToken = nextPageToken ?? null;
    const reqSessionId = activeSessionIdRef.current;
    if ((!cursor && !pageToken) || loadingMoreRef.current || !activeRef.current) return;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    userTouchedRef.current = true;
    const seq = listSeqRef.current;
    try {
      const result = await portRef.current.list({
        filter: filterRef.current,
        after: cursor,
        pageToken,
        expectedSessionId: reqSessionId,
      });
      // AUD-R02: responses fenced out by a clear/delete/reload must not touch rows or cursors.
      if (activeSessionIdRef.current !== reqSessionId || listSeqRef.current !== seq) return;
      if (!result || !Array.isArray(result.entries)) return;
      const resultCursor = result.nextCursor ?? null;
      const resultToken = result.nextPageToken ?? null;
      const repeated = cursorsEqual(resultCursor, cursor) && resultToken === pageToken;
      const filteredMore = filterPendingDeleted(result.entries, {
        reconcileMissing: !repeated && !resultCursor && !resultToken,
        hasMore: Boolean(!repeated && (resultCursor || resultToken)),
        filter: filterRef.current,
      });
      setEntries((prev) => {
        const byId = new Map(prev.map((entry) => [entry.entryId, entry]));
        for (const entry of videoHistoryEntries(filteredMore)) byId.set(entry.entryId, entry);
        return [...byId.values()];
      });
      // AUD-R10: a response repeating the request cursor would loop forever; stop.
      if (repeated) {
        setNextCursor(null);
        setNextPageToken(null);
      } else {
        continueAfter(result);
      }
      setLoadMoreError(false);
    } catch (err) {
      if (activeSessionIdRef.current !== reqSessionId || listSeqRef.current !== seq) return;
      const parsed = normalizeHistoryError(err);
      if (parsed.code === "session_changed" || parsed.code === "stale_session") {
        onSessionChangedRef.current?.(parsed, reqSessionId);
      } else {
        setLoadMoreError(true);
      }
    } finally {
      // AUD-R02: a stale continuation's finally must not reset the current chain's loading.
      if (activeSessionIdRef.current === reqSessionId && listSeqRef.current === seq) {
        loadingMoreRef.current = false;
        setLoadingMore(false);
      }
    }
  }, [nextCursor, nextPageToken]);

  useEffect(() => {
    listSeqRef.current += 1;
    tokenSeqRef.current += 1;
    hasLoadedRef.current = false;
    prefetchConsumedRef.current = false;
    userTouchedRef.current = false;
    deletedPendingRef.current.clear();
    setOwnerSessionId(sessionId);
    setEntries([]);
    setNextCursor(null);
    setNextPageToken(null);
    setLoadingMore(false);
    loadingMoreRef.current = false;
    setLoadMoreError(false);
    setFilter("all");
    setViewMode("list");
    setError(null);
    setConfirm(null);
    setSelection({ selectedIds: [], anchorId: null });
    setDeleteConfirm(null);
    setDeleteError(null);
    removalsRef.current.clear();
    clearsRef.current = [];
    if (activeRef.current) {
      pendingInitialLoadRef.current = false;
      void loadList("all", sessionId, true);
    } else {
      pendingInitialLoadRef.current = true;
    }

    return () => {
      listSeqRef.current += 1;
      tokenSeqRef.current += 1;
    };
  }, [sessionId, loadList]);

  // AUD-R11: a late or replaced prefetch prop must never reset the chosen filter
  // or a dirtied list; it only feeds the next guarded bootstrap consumption.
  useEffect(() => {
    if (initialSnapshot) prefetchRef.current = { sessionId, snapshot: initialSnapshot };
  }, [initialSnapshot, sessionId]);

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
      userTouchedRef.current = true;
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
      setDeleteError(null);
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
    setConfirm(null);
  }, []);

  /** CON-P-4 (UX-01, CONS-R7): the rows leave in the frame of the confirm; the answer settles them. */
  const startRemoval = useCallback((removedIds: Iterable<string>) => {
    const ids = new Set(removedIds);
    const before = [...removalsRef.current.values()].filter((open) => open.filter === filterRef.current)
      .reduce<HistoryEntry[]>(restoreEntries, entriesRef.current);
    // AUD-R02: an in-flight list/append must not repaint the removed rows.
    const listSeq = ++listSeqRef.current;
    const removalId = ++removalIdRef.current;
    const removal: Removal = {
      id: removalId, ids, before, selection: selectionRef.current, filter: filterRef.current, listSeq, nextCursor, nextPageToken,
    };
    removalsRef.current.set(removalId, removal);
    if (ids.has(NOT_LOADED_ROWS)) clearsRef.current.push(removal);
    markDeletedPending(ids, before);
    tokenSeqRef.current += 1;
    prefetchConsumedRef.current = true;
    userTouchedRef.current = true;
    loadingMoreRef.current = false;
    setLoadingMore(false);
    setLoadMoreError(false);
    setEntries((prev) => prev.filter((entry) => !ids.has(entry.entryId)));
    return removalId;
  }, [markDeletedPending, nextCursor, nextPageToken]);

  /** Takes the removal out of the open ones; null when its session has ended since. */
  const endRemoval = useCallback((removalId: number) => {
    const removal = removalsRef.current.get(removalId) ?? null;
    removalsRef.current.delete(removalId);
    return removal;
  }, []);

  /** A failure gives back exactly the rows of this removal, into the list as it is now. */
  const rollBackRemoval = useCallback((removal: Removal) => {
    clearsRef.current = clearsRef.current.filter((clear) => clear !== removal);
    const laterClear = clearsRef.current.find((clear) => clear.id > removal.id);
    if (laterClear) {
      // These rows are part of what that clear removes; they come back only if it fails as well.
      for (const id of removal.ids) laterClear.ids.add(id);
      return;
    }
    for (const id of removal.ids) deletedPendingRef.current.delete(id);
    // Under another filter the list belongs to another question; its next read has the rows.
    if (filterRef.current !== removal.filter) return;
    setEntries((prev) => restoreEntries(prev, removal));
    setSelection((prev) => (prev.selectedIds.length === 0 ? removal.selection : prev));
    if (listSeqRef.current === removal.listSeq) {
      setNextCursor(removal.nextCursor);
      setNextPageToken(removal.nextPageToken);
    }
  }, []);

  const submitClearConfirm = useCallback(async () => {
    if (!confirm || !confirm.token || confirm.submitting || confirm.loadingToken || sentConfirmRef.current === confirm) {
      return;
    }
    sentConfirmRef.current = confirm;
    const reqSessionId = activeSessionIdRef.current;
    const { scope, token, entryName, origin } = confirm;
    const removalId = startRemoval(scope.kind === "all"
      ? [...entriesRef.current.map((entry) => entry.entryId), NOT_LOADED_ROWS]
      : [scope.entryId]);
    if (scope.kind === "all") {
      setNextCursor(null);
      setNextPageToken(null);
    }
    setConfirm(null);

    try {
      await portRef.current.clear({
        scope,
        token,
        expectedSessionId: reqSessionId,
      });
      if (!endRemoval(removalId)) return;
      onPublishFeedback?.(
        // CON-P-5: single-item removal reports with the 删除记录 verb + count.
        scope.kind === "all" ? zhCN.history.clearSuccessAll : zhCN.history.deleteSuccess(1),
        "check",
      );
    } catch (err) {
      const removal = endRemoval(removalId);
      if (!removal) return;
      const parsed = normalizeHistoryError(err);
      // CON-P-4: undo the optimistic removal before reporting.
      rollBackRemoval(removal);
      if (parsed.code === "session_changed" || parsed.code === "stale_session") {
        onSessionChanged?.(parsed, reqSessionId);
        return;
      }
      // The list was read while the rows were hidden: under another filter, or up to an end that is none now.
      if (filterRef.current !== removal.filter || listSeqRef.current !== removal.listSeq) void loadList(filterRef.current, reqSessionId, false, { silent: true });
      const anyDialogOpen = typeof document !== "undefined"
        && document.querySelector("dialog[open], [role='dialog']") !== null;
      const canShowInPage = mountedRef.current && activeRef.current;
      if (parsed.code === "confirmation_invalidated") {
        if (canShowInPage && !anyDialogOpen) {
          // The pending scope changed server-side: reopen the confirm with a fresh token.
          setConfirm({
            scope,
            entryName,
            token: null,
            affectedCount: null,
            loadingToken: true,
            submitting: false,
            notice: zhCN.history.clearInvalidatedNotice,
            origin,
          });
          void requestClearToken(scope, reqSessionId, zhCN.history.clearInvalidatedNotice);
        } else {
          feedback?.publish({
            kind: "error",
            tone: "error",
            region: "app",
            replaceKey: `history-clear:${removalId}`,
            message: scope.kind === "all" ? zhCN.history.clearFailedNotice : zhCN.history.deleteFailedNotice,
          });
        }
        return;
      }
      const message = scope.kind === "all" ? zhCN.history.clearFailedNotice : zhCN.history.deleteFailedNotice;
      if (canShowInPage) {
        setDeleteError(message);
      } else {
        feedback?.publish({
          kind: "error",
          tone: "error",
          region: "app",
          replaceKey: `history-clear:${removalId}`,
          message,
        });
      }
    }
  }, [confirm, endRemoval, feedback, loadList, onPublishFeedback, onSessionChanged, requestClearToken, rollBackRemoval, startRemoval]);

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

  // SEL-R3: the group toggle replaces the selection outright; no anchor survives it.
  const replaceHistorySelection = useCallback((ids: readonly string[]) => {
    setSelection({ selectedIds: [...ids], anchorId: null });
  }, []);

  const openDeleteConfirm = useCallback((
    origin: HTMLElement | null,
    entryIdsOverride?: readonly string[],
    entryName?: string,
  ) => {
    const ids = entryIdsOverride ? [...entryIdsOverride] : selectionRef.current.selectedIds;
    if (ids.length === 0 || ids.length > HISTORY_DELETE_MAX_ENTRIES) return;
    setDeleteError(null);
    setDeleteConfirm({ entryIds: [...ids], ...(entryName !== undefined ? { entryName } : {}), submitting: false, origin });
  }, []);

  const cancelDeleteConfirm = useCallback(() => {
    setDeleteConfirm(null);
  }, []);

  const submitDeleteConfirm = useCallback(async () => {
    const pending = deleteConfirm;
    const port = portRef.current;
    const deleteEntries = port.deleteEntries?.bind(port);
    if (!pending || pending.submitting || sentConfirmRef.current === pending || !deleteEntries) return;
    sentConfirmRef.current = pending;
    const reqSessionId = activeSessionIdRef.current;
    const removalId = startRemoval(pending.entryIds);
    setDeleteConfirm(null);
    try {
      await deleteEntries({ entryIds: pending.entryIds, expectedSessionId: reqSessionId });
      if (!endRemoval(removalId)) return;
      onPublishFeedback?.(zhCN.history.deleteSuccess(pending.entryIds.length), "check");
    } catch (err) {
      const removal = endRemoval(removalId);
      if (!removal) return;
      const parsed = normalizeHistoryError(err);
      // CON-P-4: roll the optimistic removal (and the selection it pruned) back.
      rollBackRemoval(removal);
      if (mountedRef.current && activeRef.current) {
        setDeleteError(zhCN.history.deleteFailedNotice);
      } else {
        feedback?.publish({
          kind: "error",
          tone: "error",
          region: "app",
          replaceKey: `history-delete:${removalId}`,
          message: zhCN.history.deleteFailedNotice,
        });
      }
      if (parsed.code === "session_changed" || parsed.code === "stale_session") {
        onSessionChangedRef.current?.(parsed, reqSessionId);
        return;
      }
      if (parsed.code === "invalid_input") return;
      void loadList(filterRef.current, reqSessionId, false, { silent: true });
    }
  }, [deleteConfirm, endRemoval, feedback, loadList, onPublishFeedback, rollBackRemoval, startRemoval]);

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
    loadMoreError,
    openClearConfirm,
    cancelClearConfirm,
    submitClearConfirm,
    selectedIds: selection.selectedIds,
    selectHistoryEntry,
    clearHistorySelection,
    replaceHistorySelection,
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
