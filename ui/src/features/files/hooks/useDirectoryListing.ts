import { listingContinuation } from "../state/reducer/helpers";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MutableRefObject } from "react";
import { zhCN } from "../../../locales/zh-CN";
import {
  beginDirectoryNavigation,
  beginLocalRefresh,
  beginLoadMore,
  beginRetryInitial,
  changeDriveQuery,
  createInitialFilesState,
  markRestoredEntries,
  reinsertRestoredEntries,
  restoreDriveRootList,
  restoreFacetList,
  setFilesViewMode,
  settleFilesRequest,
} from "../state/reducer";
import { pendingRestoreEntries, sameRestoreScope } from "../state/restoreRecords";
import { watchLoadMoreSentinel } from "../../../components/loadMoreSentinel";
import { useSessionChangedNotice } from "../../../components/useSessionChangedNotice";
import { measureRestoreSnapshot, playRestoreMotion, RESTORE_FLAG_MS } from "../motion/restoreMotion";
import { folderDisplayKey } from "../state/displayModeMemory";
import type { DriveDisplayModesController } from "../state/displayModeMemory";
import type {
  DriveFacet,
  DriveChangeEvent,
  DrivePort,
  DrivePortError,
  DriveQueryOptions,
  FilesState,
  RequestScope,
} from "../state/types";
import { useFacetScope } from "./useFacetScope";
import { watchScrollRestore, type ScrollRestoreClock } from "./watchScrollRestore";
import { peekFacetSnapshot, readFacetSnapshot, saveFacetSnapshot, updateFacetSnapshot } from "../state/facetSnapshots";

const EMPTY_RESTORE_IDS: ReadonlySet<string> = new Set();

/** R59-F C6: answers painted within this window count as "from the local cache". */
export const FAST_PAINT_MS = 200;

/** Watchdog: a dispatched list request that never settles must not starve
 * the single inFlight slot (json plane caps at 20 s; 30 s leaves headroom). */
export const LISTING_STALL_TIMEOUT_MS = 30_000;

interface UseDirectoryListingOptions {
  sessionId: string;
  drivePort: DrivePort;
  canList: boolean;
  facet: DriveFacet | null;
  refreshFacetSnapshots?: boolean;
  rootResetSignal: number;
  contentRevision: number;
  /** BRW-B18a: a completed trash restore; re-insert same-scope rows and silently revalidate. */
  trashRestore?: { key: number; restoredIds: string[] } | null;
  pageRef: MutableRefObject<HTMLDivElement | null>;
  tailRef: MutableRefObject<HTMLDivElement | null>;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  displayModes?: DriveDisplayModesController;
}

export function useDirectoryListing({
  sessionId,
  drivePort,
  canList,
  facet,
  refreshFacetSnapshots = true,
  rootResetSignal,
  contentRevision,
  trashRestore,
  pageRef,
  tailRef,
  onSessionChanged,
  displayModes,
}: UseDirectoryListingOptions) {
  const [viewState, setViewState] = useState<{
    files: FilesState;
    sessionChangedError: { error: DrivePortError; epoch: number } | null;
  }>(() => ({
    files: createInitialFilesState(
      sessionId,
      facet,
      displayModes ? displayModes.resolve(folderDisplayKey(null, facet)) : undefined,
    ),
    sessionChangedError: null,
  }));
  const state = viewState.files;
  const collectionScope = useRef({ sessionId, epoch: state.collectionEpoch });
  collectionScope.current = { sessionId, epoch: state.collectionEpoch };
  const stateRef = useRef(state);
  stateRef.current = state;

  const mountedRef = useRef(true);
  const drivePortRef = useRef(drivePort);
  drivePortRef.current = drivePort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const lastExecutedScopeRef = useRef<string | null>(null);
  const lastRootResetRef = useRef<number>(rootResetSignal);
  const lastContentRevisionRef = useRef<number>(contentRevision);
  const lastRestoreSignalKeyRef = useRef<number>(-1);
  const restoreFlagTimerRef = useRef<number | null>(null);
  // BRW-B18c: ids currently showing the restore tint. React owns this so the flag survives the row
  // being remounted by virtualisation; restoreMotion.ts only plays the transient entrance/FLIP.
  const [restoringIds, setRestoringIds] = useState<ReadonlySet<string>>(() => new Set());
  // BRW-B18c: rows re-inserted by the last restore signal, plus the pre-insert neighbour
  // positions used for the FLIP. Cleared once the entrance has been painted.
  const pendingRestoreRef = useRef<{ key: number; ids: string[]; snapshot: Map<string, number> } | null>(null);
  const lastSessionPropRef = useRef<string>(sessionId);
  const lastFacetPropRef = useRef<DriveFacet | null>(facet);
  // R59-F C6: an initial page painted within FAST_PAINT_MS is rendered without
  // the content fade-in (the local answer behaves like the official client's).
  const [suppressArrivalFade, setSuppressArrivalFade] = useState(false);
  const initialRequestAtRef = useRef<{ scopeKey: string; at: number } | null>(null);
  const pendingScrollRestoreRef = useRef<(ScrollRestoreClock & { top: number; token: number }) | null>(null);
  const scrollRestoreTokenRef = useRef(0);
  const pendingChangeScopeRef = useRef<string | null>(null);
  // BRW-B18-R1: a restore signal that landed while a request was in flight; its deferred
  // revalidation must run with the restore's own options once the slot frees.
  const pendingRestoreRevalidationRef = useRef<{ localOnly: boolean; silent: boolean; keepTailPages: boolean } | null>(null);
  const listingRevalidationRef = useRef<string | null>(null);
  // FE-PERF-04: raw scroll only captures the position; the snapshot clone runs
  // at most once per frame (or on unmount).
  const pendingFacetScrollRef = useRef<{ state: FilesState; top: number } | null>(null);
  const currentScopeKey = () => {
    const current = stateRef.current;
    return `${current.sessionId}|${current.facet ?? ""}|${current.parentId ?? ""}`;
  };

  const updateFiles = useCallback((updater: (prev: FilesState) => FilesState) => {
    setViewState((prev) => {
      const next = updater(prev.files);
      return next === prev.files ? prev : { ...prev, files: next };
    });
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (restoreFlagTimerRef.current !== null) window.clearTimeout(restoreFlagTimerRef.current);
    };
  }, []);

  useSessionChangedNotice(
    viewState.sessionChangedError,
    state.requestEpoch,
    state.sessionId,
    sessionId,
    onSessionChangedRef,
  );

  const restoreFacetScroll = useCallback((top: number) => {
    scrollRestoreTokenRef.current += 1;
    const startedAt = performance.now();
    pendingScrollRestoreRef.current = {
      top, token: scrollRestoreTokenRef.current, startedAt, lastProgressAt: startedAt, progressKey: "",
    };
  }, []);

  const cancelPendingScrollRestore = useCallback(() => {
    scrollRestoreTokenRef.current += 1;
    pendingScrollRestoreRef.current = null;
  }, []);

  useEffect(() => {
    if (lastRootResetRef.current === rootResetSignal) {
      return;
    }
    lastRootResetRef.current = rootResetSignal;
    const scope = stateRef.current;
    if (scope.parentId === null && (scope.loadStatus === "ready" || scope.loadStatus === "empty")) {
      listingRevalidationRef.current = null;
      updateFiles((prev) => beginRetryInitial(prev));
      return;
    }
    if (scope.facet && scope.parentId !== null) {
      // BRW-B16.4: re-clicking the active facet while inside one of its folders
      // returns to the facet list (BRW-B15 paint when cached) and re-issues page 1.
      const snapshot = readFacetSnapshot(sessionId, scope.facet);
      if (snapshot) restoreFacetScroll(snapshot.scrollTop);
      const resolved = displayModes?.resolve(folderDisplayKey(null, scope.facet));
      updateFiles((prev) => restoreFacetList(prev, snapshot?.state ?? null, resolved ? {
        query: { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst },
        viewMode: resolved.viewMode,
      } : undefined));
      return;
    }
    // BRW-B21a: a root re-click or reset repaints the scope's session snapshot (facets and
    // the drive root alike) and reissues page 1 as one silent revalidation, so the sidebar
    // never renders an empty frame. Without a snapshot it re-issues as before (R59-C / BRW-B10).
    const rootSnapshot = readFacetSnapshot(sessionId, scope.facet);
    if (rootSnapshot) {
      restoreFacetScroll(scope.facet ? rootSnapshot.scrollTop : 0);
      const resolved = displayModes?.resolve(folderDisplayKey(null, scope.facet));
      updateFiles((prev) => scope.facet
        ? restoreFacetList(prev, rootSnapshot.state, resolved ? {
          query: { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst },
          viewMode: resolved.viewMode,
        } : undefined)
        : restoreDriveRootList({ ...prev, facet: null, parentId: null }, rootSnapshot.state));
      return;
    }
    updateFiles((prev) => {
      if (prev.facet || prev.parentId === null) {
        // R59-C / BRW-B10: re-clicking the active sidebar entry (全部文件 / 最近添加 / 已加星标)
        // must re-issue page 1 even when the prop is unchanged or after an error.
        return beginRetryInitial(prev);
      }
      const resolved = displayModes?.resolve(folderDisplayKey(null, prev.facet));
      return beginDirectoryNavigation(prev, {
        parentId: null,
        breadcrumbs: [{ id: null, name: zhCN.files.rootAncestor }],
        query: resolved ? { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst } : undefined,
        viewMode: resolved?.viewMode,
      });
    });
  }, [displayModes, restoreFacetScroll, rootResetSignal, sessionId, updateFiles]);

  useEffect(() => {
    if (!displayModes) return;
    const key = folderDisplayKey(stateRef.current.parentId, stateRef.current.facet);
    const resolved = displayModes.resolve(key);
    updateFiles((prev) => {
      let next = changeDriveQuery(prev, {
        sortField: resolved.sortField,
        sortDirection: resolved.sortDirection,
        foldersFirst: resolved.foldersFirst,
      });
      next = setFilesViewMode(next, resolved.viewMode);
      return next;
    });
  }, [displayModes, displayModes?.version, updateFiles]);

  useEffect(() => {
    if (lastContentRevisionRef.current === contentRevision) {
      return;
    }
    lastContentRevisionRef.current = contentRevision;
    listingRevalidationRef.current = null;
    updateFiles((prev) => beginRetryInitial(prev));
  }, [contentRevision, updateFiles]);

  // BRW-B18a/b: a trash restore never reloads like contentRevision does. Re-insert the rows the
  // listing itself removed (same scope only, at their pre-delete index) and reconcile with one
  // silent revalidation, so the pages, scroll position and selection of surviving rows survive.
  useEffect(() => {
    const signal = trashRestore;
    if (!signal || lastRestoreSignalKeyRef.current === signal.key) return;
    lastRestoreSignalKeyRef.current = signal.key;
    // BRW-B18-R10: one duration source — the JS flag owns the tint length and hands it to CSS.
    pageRef.current?.style.setProperty("--mp-restore-tint-duration", `${RESTORE_FLAG_MS}ms`);
    const restoredIds = new Set(signal.restoredIds);
    const snapshot = pageRef.current ? measureRestoreSnapshot(pageRef.current) : new Map<string, number>();
    // Compute synchronously from the current state: setViewState updaters run in the render
    // phase, so reading them back here would be empty.
    const current = stateRef.current;
    const scope = { sessionId: current.sessionId, parentId: current.parentId, facet: current.facet };
    const entries = current.restorableTrash && sameRestoreScope(current.restorableTrash.scope, scope)
      ? pendingRestoreEntries(current.restorableTrash, restoredIds)
      : [];
    const inserted = entries.map((item) => item.entry.id);
    // BRW-B18-R1: with a request in flight, beginLocalRefresh would be a no-op. The re-inserted
    // rows and the restore record (with its claims) survive the settle; the one silent
    // revalidation is deferred through pendingChangeScopeRef and tail-preserving as scheduled.
    const deferred = current.inFlight !== null;
    updateFiles((prev) => {
      const marked = markRestoredEntries(reinsertRestoredEntries(prev, entries), inserted);
      return beginLocalRefresh(marked, { localOnly: false, silent: true, keepTailPages: true });
    });
    if (deferred) {
      pendingChangeScopeRef.current = currentScopeKey();
      pendingRestoreRevalidationRef.current = { localOnly: false, silent: true, keepTailPages: true };
    }
    if (inserted.length > 0) {
      pendingRestoreRef.current = { key: signal.key, ids: inserted, snapshot };
      setRestoringIds(new Set(inserted));
      if (restoreFlagTimerRef.current !== null) window.clearTimeout(restoreFlagTimerRef.current);
      restoreFlagTimerRef.current = window.setTimeout(() => {
        restoreFlagTimerRef.current = null;
        setRestoringIds(EMPTY_RESTORE_IDS);
        // BRW-B18-R7: a pending FLIP whose rows never painted expires with the flag.
        if (pendingRestoreRef.current?.key === signal.key) pendingRestoreRef.current = null;
      }, RESTORE_FLAG_MS);
    }
  }, [trashRestore, pageRef, updateFiles]);

  useFacetScope({
    sessionId,
    facet,
    lastExecutedScopeRef,
    lastFacetPropRef,
    lastSessionPropRef,
    setViewState,
    displayModes,
    restoreScrollTop: restoreFacetScroll,
  });

  useLayoutEffect(() => {
    const pending = pendingRestoreRef.current;
    if (!pending) return;
    const container = pageRef.current;
    if (!container) {
      pendingRestoreRef.current = null;
      return;
    }
    // Wait for the re-inserted rows to actually paint, then run the entrance + neighbour FLIP once.
    const present = pending.ids.some((id) =>
      Array.from(container.querySelectorAll<HTMLElement>("[data-entry-id]")).some((el) => el.dataset.entryId === id));
    if (!present) return;
    pendingRestoreRef.current = null;
    playRestoreMotion(container, pending.ids, pending.snapshot);
  }, [state.items, state.viewMode, pageRef]);

  const previousQueryScope = useRef(state);
  useLayoutEffect(() => {
    const previous = previousQueryScope.current;
    previousQueryScope.current = state;
    if (previous.query === state.query || previous.collectionEpoch !== state.collectionEpoch
      || previous.parentId !== state.parentId || previous.facet !== state.facet || previous.sessionId !== state.sessionId) return;
    cancelPendingScrollRestore();
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (scroll) scroll.scrollTop = 0;
  }, [cancelPendingScrollRestore, pageRef, state]);

  useLayoutEffect(() => {
    const request = pendingScrollRestoreRef.current;
    if (!request) return;
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) {
      pendingScrollRestoreRef.current = null;
      return;
    }
    if (request.top === 0) {
      scroll.scrollTop = 0;
      pendingScrollRestoreRef.current = null;
      return;
    }
    const scope = stateRef.current;
    if (scope.parentId !== null || scope.sessionId !== sessionId || scope.facet !== facet) {
      pendingScrollRestoreRef.current = null;
      return;
    }
    return watchScrollRestore({
      scroll,
      top: request.top,
      clock: request,
      isCurrent: () => {
        const current = stateRef.current;
        return pendingScrollRestoreRef.current?.token === request.token
          && current.parentId === null && current.sessionId === sessionId && current.facet === facet;
      },
      isReady: () => {
        const current = stateRef.current;
        // BRW-B15/B16: rows of the restored list, no listing request, and either the
        // scroller can hold the kept top or paging cannot grow the list again.
        if (current.inFlight !== null || current.localRefreshItems !== undefined) return false;
        const ids = new Set(current.items.map((item) => item.id));
        const rows = pageRef.current?.querySelectorAll<HTMLElement>('[role="option"]');
        if (!rows?.length || !Array.from(rows).every((row) => {
          const id = row.dataset.entryId;
          return !id || ids.has(id);
        })) return false;
        const measured = scroll.scrollHeight > 0 && scroll.clientHeight > 0;
        const maxTop = Math.max(0, scroll.scrollHeight - scroll.clientHeight);
        const canHold = measured && maxTop + 1 >= request.top;
        const growing = current.paginationStatus === "has_more"
          || current.paginationStatus === "loading_more"
          || current.paginationStatus === "idle";
        return canHold || !growing;
      },
      readProgress: () => {
        const current = stateRef.current;
        return {
          key: `${current.items.length}|${current.paginationStatus}|${current.inFlight?.epoch ?? ""}|${current.inFlight?.kind ?? ""}|${current.localRefreshItems?.length ?? ""}`,
          busy: current.inFlight !== null || current.localRefreshItems !== undefined,
        };
      },
      finish: () => {
        if (pendingScrollRestoreRef.current?.token === request.token) pendingScrollRestoreRef.current = null;
      },
      cancel: cancelPendingScrollRestore,
    });
  }, [cancelPendingScrollRestore, facet, pageRef, sessionId, state.facet, state.sessionId, state.parentId, state.loadStatus, state.inFlight, state.paginationStatus, state.localRefreshItems]);

  // BRW-B21a: the drive root keeps a snapshot too; BRW-B16 keeps drilled folders out of it.
  useEffect(() => {
    const pending = pendingFacetScrollRef.current;
    if (pending) {
      pendingFacetScrollRef.current = null;
      const target = state.facet === pending.state.facet && state.parentId === pending.state.parentId
        ? state
        : pending.state;
      saveFacetSnapshot(target, pending.top);
      return;
    }
    saveFacetSnapshot(state);
  }, [pageRef, state]);

  // BRW-B15 owns scroll with the facet snapshot, not with a transient page
  // render.  This captures the last scroll before a facet is hidden/unmounted.
  useEffect(() => {
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (!scroll) return;
    let rafId: number | null = null;
    const flush = () => {
      rafId = null;
      const pending = pendingFacetScrollRef.current;
      pendingFacetScrollRef.current = null;
      if (!pending) return;
      const current = stateRef.current;
      // Prefer the newest state when the captured scroll belongs to the same scope.
      const target = current.facet && current.facet === pending.state.facet
        && current.parentId === pending.state.parentId
        ? current
        : pending.state;
      saveFacetSnapshot(target, pending.top);
    };
    const schedule = () => {
      const current = stateRef.current;
      if (current.facet) pendingFacetScrollRef.current = { state: current, top: scroll.scrollTop };
      if (rafId === null) rafId = requestAnimationFrame(flush);
    };
    scroll.addEventListener("scroll", schedule, { passive: true });
    return () => {
      scroll.removeEventListener("scroll", schedule);
      if (rafId !== null) cancelAnimationFrame(rafId);
      flush();
    };
  }, [facet, pageRef, sessionId, stateRef]);

  const refreshForChange = useCallback((event: DriveChangeEvent) => {
    const current = stateRef.current;
    // BRW-B15: keep cached facet snapshots fresh when a change event targets them.
    // BRW-B16: while drilling a folder inside a facet, the live view is not the facet
    // list, so the list's own snapshot must still be refreshed here.
    for (const targetFacet of refreshFacetSnapshots ? event.facets : []) {
      if (targetFacet === current.facet && current.parentId === null) continue;
      const snap = peekFacetSnapshot(sessionId, targetFacet);
      if (!snap || !drivePortRef.current.listFacet) continue;
      const { foldersFirst: _foldersFirst, ...facetQuery } = snap.state.query;
      const expectedSession = sessionId;
      void drivePortRef.current.listFacet({
        facet: targetFacet,
        ...facetQuery,
        expectedSessionId: expectedSession,
        localOnly: true,
      }).then((data) => {
        if (!mountedRef.current) return;
        updateFacetSnapshot(expectedSession, targetFacet, (latest) => {
          const refreshed = beginLocalRefresh(
            { ...latest.state, inFlight: null, pendingOverlay: [] },
            { localOnly: true, silent: true },
          );
          const scope = refreshed.inFlight;
          if (!scope) return latest.state;
          return settleFilesRequest(refreshed, scope, { ok: true, data }).state;
        });
      }, () => undefined);
    }

    // BRW-B16: a folder inside a facet is a folder listing — it matches on its parent,
    // not on facet events; only the facet list itself matches the facet scope.
    const folderMatches = (current.facet === null || current.parentId !== null)
      && event.parents.includes(current.parentId);
    const facetMatches = current.facet !== null && current.parentId === null
      && event.facets.includes(current.facet);
    if (!folderMatches && !facetMatches) return;
    const key = currentScopeKey();
    if (current.inFlight || current.localRefreshItems !== undefined || (current.paginationStatus === "has_more" && listingContinuation(current.nextCursor) === "reconcile")) {
      pendingChangeScopeRef.current = key;
      return;
    }
    updateFiles((prev) => beginLocalRefresh(prev));
  }, [refreshFacetSnapshots, sessionId, updateFiles]);

  useEffect(() => {
    const subscribe = drivePortRef.current.subscribeChanges;
    if (!subscribe) return;
    return subscribe({ expectedSessionId: sessionId }, refreshForChange);
  }, [sessionId, refreshForChange]);

  useEffect(() => {
    if (state.inFlight !== null || state.localRefreshItems !== undefined || pendingChangeScopeRef.current !== currentScopeKey()) return;
    if (state.paginationStatus === "has_more" && listingContinuation(state.nextCursor) === "reconcile") return;
    pendingChangeScopeRef.current = null;
    const restoreRefresh = pendingRestoreRevalidationRef.current;
    pendingRestoreRevalidationRef.current = null;
    updateFiles((prev) => beginLocalRefresh(prev, restoreRefresh ?? undefined));
  }, [state.inFlight, state.sessionId, state.parentId, state.facet, updateFiles]);

  // Execute the active inFlight request exactly once per scope key
  useEffect(() => {
    const scope: RequestScope | null = state.inFlight;
    if (!scope || !canList || scope.sessionId !== sessionId) {
      return;
    }
    const scopeKey = `${scope.sessionId}|${scope.facet ?? ""}|${scope.parentId ?? ""}|${scope.epoch}|${scope.cursor ?? ""}|${scope.kind}`;
    if (lastExecutedScopeRef.current === scopeKey) {
      return;
    }
    lastExecutedScopeRef.current = scopeKey;
    if (scope.kind === "initial") {
      initialRequestAtRef.current = { scopeKey, at: performance.now() };
      setSuppressArrivalFade(Boolean(scope.preserveVisible));
    }

    const applyOutcome = (
      outcome: { ok: true; data: unknown } | { ok: false; error: unknown },
    ) => {
      if (!mountedRef.current) {
        return;
      }
      if (scope.kind === "initial") {
        const started = initialRequestAtRef.current;
        setSuppressArrivalFade(
          Boolean(scope.preserveVisible) || (outcome.ok
          && started !== null
          && started.scopeKey === scopeKey
          && performance.now() - started.at < FAST_PAINT_MS),
        );
      } else {
        setSuppressArrivalFade(false);
      }
      // Functional updater prevents a same-frame stale response from overwriting a queued newer state
      setViewState((prev) => {
        const settled = settleFilesRequest(prev.files, scope, outcome);
        if (settled.state === prev.files && !settled.notifySessionChanged) {
          return prev;
        }
        return {
          files: settled.state,
          sessionChangedError:
            settled.notifySessionChanged && settled.state.error
              ? { error: settled.state.error, epoch: scope.epoch }
              : null,
        };
      });
    };

    // drive_list_facet rejects unknown fields; facets have no folders-on-top.
    // BRW-B16: the facet query serves only the facet list; a folder opened inside
    // the facet lists through the normal directory path.
    const facetScope = scope.facet != null && scope.parentId === null ? scope.facet : null;
    const { foldersFirst: _foldersFirst, ...facetQuery } = scope.query;
    const list = facetScope !== null
      ? drivePortRef.current.listFacet
        ? drivePortRef.current.listFacet({
            facet: facetScope,
            ...facetQuery,
            cursor: scope.cursor,
            expectedSessionId: scope.sessionId,
            localOnly: scope.localOnly,
          })
        : Promise.reject({
            code: "unsupported_capability",
            messageKey: "ipc.unsupported_capability",
            retry: "none",
          })
      : drivePortRef.current.listDirectory({
            ...scope.query,
            parentId: scope.parentId,
            cursor: scope.cursor,
            expectedSessionId: scope.sessionId,
            localOnly: scope.localOnly,
          });
    const settle = (outcome: { ok: true; data: unknown } | { ok: false; error: unknown }) => {
      window.clearTimeout(stallTimer);
      applyOutcome(outcome);
    };
    // A never-settling request would hold the single inFlight slot forever,
    // starving every later refresh/load-more (all gated on inFlight === null).
    const stallTimer = window.setTimeout(() => {
      settle({
        ok: false,
        error: { code: "ipc_timeout", messageKey: "drive.load_failed", retry: "manual" },
      });
    }, LISTING_STALL_TIMEOUT_MS);
    list.then(
      (data) => settle({ ok: true, data }),
      (error) => settle({ ok: false, error }),
    );
    return () => window.clearTimeout(stallTimer);
  }, [state.inFlight, canList, sessionId]);

  const changeQuery = useCallback(
    (query: Partial<DriveQueryOptions>) => {
      cancelPendingScrollRestore();
      if (
        displayModes
        && (query.sortField !== undefined || query.sortDirection !== undefined || query.foldersFirst !== undefined)
      ) {
        const current = stateRef.current;
        displayModes.saveSort(folderDisplayKey(current.parentId, current.facet), {
          sortField: query.sortField ?? current.query.sortField,
          sortDirection: query.sortDirection ?? current.query.sortDirection,
          foldersFirst: query.foldersFirst ?? current.query.foldersFirst,
        });
      }
      updateFiles((prev) => {
        const next = changeDriveQuery(prev, query);
        if (next !== prev && prev.loadStatus !== "loading") {
          listingRevalidationRef.current = `${next.sessionId}|${next.facet ?? ""}|${next.parentId ?? ""}`;
        }
        return next;
      });
    },
    [cancelPendingScrollRestore, displayModes, updateFiles],
  );

  // A new query revalidates after its local paint and continuations settle.
  useEffect(() => {
    const pendingScope = listingRevalidationRef.current;
    if (!pendingScope) return;
    if (pendingScope !== currentScopeKey() || state.inFlight?.reconcileInPlace) {
      listingRevalidationRef.current = null;
      return;
    }
    if (state.inFlight !== null || state.localRefreshItems !== undefined) return;
    updateFiles((prev) => {
      if (prev.inFlight !== null || prev.localRefreshItems !== undefined) return prev;
      listingRevalidationRef.current = null;
      return beginLocalRefresh(prev, { localOnly: false, silent: true, keepTailPages: true });
    });
  }, [state.inFlight, state.localRefreshItems, state.sessionId, state.parentId, state.facet, updateFiles]);

  const handleRetryInitial = useCallback(() => {
    updateFiles((prev) => beginRetryInitial(prev));
  }, [updateFiles]);

  const handleLoadMore = useCallback(() => {
    updateFiles((prev) => beginLoadMore(prev));
  }, [updateFiles]);

  const handleRetryAppend = useCallback(() => {
    updateFiles((prev) => beginLoadMore(prev, true));
  }, [updateFiles]);

  // DRV-R1: once page one paints, request each continuation immediately.
  useEffect(() => {
    if (state.inFlight === null && state.paginationStatus === "has_more") {
      handleLoadMore();
    }
  }, [state.inFlight, state.paginationStatus, state.nextCursor, handleLoadMore]);

  useEffect(() => {
    if (state.paginationStatus !== "has_more") return;
    return watchLoadMoreSentinel(pageRef.current, tailRef.current, handleLoadMore) ?? undefined;
  }, [state.paginationStatus, state.items, state.viewMode, handleLoadMore, pageRef, tailRef]);

  return {
    state,
    stateRef,
    collectionScope,
    mountedRef,
    drivePortRef,
    onSessionChangedRef,
    updateFiles,
    restoreFacetScroll,
    changeQuery,
    handleRetryInitial,
    handleLoadMore,
    handleRetryAppend,
    suppressArrivalFade,
    restoringIds,
  };
}
