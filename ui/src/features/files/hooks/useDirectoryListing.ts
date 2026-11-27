import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import { zhCN } from "../../../locales/zh-CN";
import {
  beginDirectoryNavigation,
  beginLoadMore,
  beginRetryInitial,
  changeDriveQuery,
  createInitialFilesState,
  settleFilesRequest,
} from "../state/reducer";
import type {
  DriveFacet,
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
}: UseDirectoryListingOptions) {
  const [viewState, setViewState] = useState<{
    files: FilesState;
    sessionChangedError: { error: DrivePortError; epoch: number } | null;
  }>(() => ({
    files: createInitialFilesState(sessionId, facet),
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
      if (prev.facet) {
        // R59-C: re-clicking the active sidebar facet must re-issue the request even when the
        // facet prop is unchanged (a previous attempt may have errored and left a stale view).
        return beginRetryInitial(prev);
      }
      if (prev.parentId === null) {
        return prev;
      }
      return beginDirectoryNavigation(prev, {
        parentId: null,
        breadcrumbs: [{ id: null, name: zhCN.files.rootAncestor }],
      });
    });
  }, [rootResetSignal, updateFiles]);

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
  });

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

    const list = scope.facet && drivePortRef.current.listFacet
      ? drivePortRef.current.listFacet({
        facet: scope.facet,
        ...scope.query,
        cursor: scope.cursor,
        expectedSessionId: scope.sessionId,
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
          });
    list.then(
      (data) => applyOutcome({ ok: true, data }),
      (error) => applyOutcome({ ok: false, error }),
    );
  }, [state.inFlight, canList, sessionId]);

  const changeQuery = useCallback(
    (query: Partial<DriveQueryOptions>) => updateFiles((prev) => changeDriveQuery(prev, query)),
    [updateFiles],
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
