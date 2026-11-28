import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import { zhCN } from "../../../locales/zh-CN";
import {
  beginDirectoryNavigation,
  beginLocalRefresh,
  beginLoadMore,
  beginRetryInitial,
  changeDriveQuery,
  createInitialFilesState,
  setFilesViewMode,
  settleFilesRequest,
} from "../state/reducer";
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

/** R59-F C6: answers painted within this window count as "from the local cache". */
export const FAST_PAINT_MS = 200;

interface UseDirectoryListingOptions {
  sessionId: string;
  drivePort: DrivePort;
  canList: boolean;
  facet: DriveFacet | null;
  rootResetSignal: number;
  contentRevision: number;
  pageRef: MutableRefObject<HTMLDivElement | null>;
  tailRef: MutableRefObject<HTMLDivElement | null>;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onDirectoryKeyChange?: (transitionKey: string) => void;
  displayModes?: DriveDisplayModesController;
}

export function useDirectoryListing({
  sessionId,
  drivePort,
  canList,
  facet,
  rootResetSignal,
  contentRevision,
  pageRef,
  tailRef,
  onSessionChanged,
  onDirectoryKeyChange,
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
  const lastSessionPropRef = useRef<string>(sessionId);
  const lastFacetPropRef = useRef<DriveFacet | null>(facet);
  // R59-F C6: an initial page painted within FAST_PAINT_MS is rendered without
  // the content fade-in (the local answer behaves like the official client's).
  const [suppressArrivalFade, setSuppressArrivalFade] = useState(false);
  const initialRequestAtRef = useRef<{ scopeKey: string; at: number } | null>(null);
  const pendingChangeScopeRef = useRef<string | null>(null);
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
    };
  }, []);

  useEffect(() => {
    onDirectoryKeyChange?.(`${state.sessionId}:${state.parentId ?? "__root__"}`);
  }, [state.sessionId, state.parentId, onDirectoryKeyChange]);

  useEffect(() => {
    const notice = viewState.sessionChangedError;
    if (notice && notice.epoch === state.requestEpoch && state.sessionId === sessionId) {
      onSessionChangedRef.current(notice.error, state.sessionId);
    }
  }, [viewState.sessionChangedError, state.requestEpoch, state.sessionId, sessionId]);

  useEffect(() => {
    if (lastRootResetRef.current === rootResetSignal) {
      return;
    }
    lastRootResetRef.current = rootResetSignal;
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
  }, [displayModes, rootResetSignal, updateFiles]);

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
    updateFiles((prev) => beginRetryInitial(prev));
  }, [contentRevision, updateFiles]);

  useFacetScope({
    sessionId,
    facet,
    lastExecutedScopeRef,
    lastFacetPropRef,
    lastSessionPropRef,
    setViewState,
    displayModes,
  });

  const refreshForChange = useCallback((event: DriveChangeEvent) => {
    const current = stateRef.current;
    const folderMatches = !current.facet && event.parents.includes(current.parentId);
    const facetMatches = current.facet !== null && event.facets.includes(current.facet);
    if (!folderMatches && !facetMatches) return;
    const key = currentScopeKey();
    if (current.inFlight) {
      pendingChangeScopeRef.current = key;
      return;
    }
    updateFiles((prev) => beginLocalRefresh(prev));
  }, [updateFiles]);

  useEffect(() => {
    const subscribe = drivePortRef.current.subscribeChanges;
    if (!subscribe) return;
    return subscribe({ expectedSessionId: sessionId }, refreshForChange);
  }, [sessionId, refreshForChange]);

  useEffect(() => {
    if (state.inFlight !== null || pendingChangeScopeRef.current !== currentScopeKey()) return;
    pendingChangeScopeRef.current = null;
    updateFiles((prev) => beginLocalRefresh(prev));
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
      setSuppressArrivalFade(false);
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
          outcome.ok
          && started !== null
          && started.scopeKey === scopeKey
          && performance.now() - started.at < FAST_PAINT_MS,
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
    const { foldersFirst: _foldersFirst, ...facetQuery } = scope.query;
    const list = scope.facet && drivePortRef.current.listFacet
      ? drivePortRef.current.listFacet({
        facet: scope.facet,
        ...facetQuery,
        cursor: scope.cursor,
        expectedSessionId: scope.sessionId,
        localOnly: scope.localOnly,
      })
      : scope.facet
        ? Promise.reject({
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
    list.then(
      (data) => applyOutcome({ ok: true, data }),
      (error) => applyOutcome({ ok: false, error }),
    );
  }, [state.inFlight, canList, sessionId]);

  const changeQuery = useCallback(
    (query: Partial<DriveQueryOptions>) => {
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
      updateFiles((prev) => changeDriveQuery(prev, query));
    },
    [displayModes, updateFiles],
  );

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
    if (state.paginationStatus === "has_more") {
      handleLoadMore();
    }
  }, [state.paginationStatus, state.nextCursor, handleLoadMore]);

  useEffect(() => {
    if (state.paginationStatus !== "has_more") return;
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    const sentinel = tailRef.current;
    if (!scroll || !sentinel) return;
    const check = () => {
      if (scroll.clientHeight > 0
        && sentinel.getBoundingClientRect().top - scroll.getBoundingClientRect().bottom <= scroll.clientHeight) {
        handleLoadMore();
      }
    };
    check();
    scroll.addEventListener("scroll", check, { passive: true });
    const resize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(check);
    resize?.observe(scroll);
    if (pageRef.current) resize?.observe(pageRef.current);
    return () => {
      scroll.removeEventListener("scroll", check);
      resize?.disconnect();
    };
  }, [state.paginationStatus, state.items, state.viewMode, handleLoadMore, pageRef, tailRef]);

  return {
    state,
    stateRef,
    collectionScope,
    mountedRef,
    drivePortRef,
    onSessionChangedRef,
    updateFiles,
    changeQuery,
    handleRetryInitial,
    handleLoadMore,
    handleRetryAppend,
    suppressArrivalFade,
  };
}
