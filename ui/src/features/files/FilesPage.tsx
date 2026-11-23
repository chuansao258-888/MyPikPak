import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { DriveDetails, type DetailResult } from "./DriveDetails";
import { DriveMenu } from "./DriveMenu";
import { DriveSort } from "./DriveSort";
import {
  Button,
  ContentHeader,
  EmptyState,
  FileList,
  Icon,
  InlineNotice,
  type BreadcrumbItem,
  type CollectionEntry,
  type CollectionViewMode,
} from "../../components";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { toCollectionEntry } from "./format";
import {
  beginDirectoryNavigation,
  beginLoadMore,
  beginRetryInitial,
  createInitialFilesState,
  changeDriveQuery,
  parseDriveDetail,
  parseDrivePortError,
  selectFilesEntry,
  setFilesViewMode,
  settleFilesRequest,
  toggleSelectAllLoaded,
} from "./reducer";
import type { DriveEntry, DriveFilter, DrivePort, DrivePortError, DriveQueryOptions, FilesState, RequestScope } from "./types";

const systemNow = () => new Date();

export interface FilesPageProps {
  sessionId: string;
  drivePort: DrivePort;
  canList?: boolean;
  compactToolbar?: HTMLElement | null;
  now?: () => Date;
  rootResetSignal: number;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onDirectoryKeyChange?: (transitionKey: string) => void;
  onDownload?: (entries: DriveEntry[]) => void;
}

export function FilesPage({
  sessionId,
  drivePort,
  canList = true,
  compactToolbar,
  now = systemNow,
  rootResetSignal,
  onSessionChanged,
  onDirectoryKeyChange,
  onDownload,
}: FilesPageProps) {
  const [viewState, setViewState] = useState<{
    files: FilesState;
    sessionChangedError: { error: DrivePortError; epoch: number } | null;
  }>(() => ({
    files: createInitialFilesState(sessionId),
    sessionChangedError: null,
  }));
  const state = viewState.files;
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const focusAfterNavigation = useRef(false);
  const detailRequest = useRef(0);
  const [details, setDetails] = useState<{
    entryId: string; sessionId: string; epoch: number; anchor: HTMLElement; result: DetailResult | null;
  } | null>(null);
  const [context, setContext] = useState<{
    entry: CollectionEntry; sessionId: string; epoch: number; anchor: HTMLElement; x: number; y: number;
  } | null>(null);
  const collectionScope = useRef({ sessionId, epoch: state.collectionEpoch });
  collectionScope.current = { sessionId, epoch: state.collectionEpoch };

  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth <= 1120 : false,
  );

  const mountedRef = useRef(true);
  const drivePortRef = useRef(drivePort);
  drivePortRef.current = drivePort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const lastExecutedScopeRef = useRef<string | null>(null);
  const lastRootResetRef = useRef<number>(rootResetSignal);
  const lastSessionPropRef = useRef<string>(sessionId);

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
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const mq = window.matchMedia("(max-width: 1120px)");
    const update = () => setIsCompactViewport(mq.matches);
    update();
    mq.addEventListener("change", update);
    return () => mq.removeEventListener("change", update);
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
      if (prev.parentId === null) {
        return prev;
      }
      return beginDirectoryNavigation(prev, {
        parentId: null,
        breadcrumbs: [{ id: null, name: zhCN.files.rootAncestor }],
      });
    });
  }, [rootResetSignal]);

  // Reset if sessionId prop changes cleanly
  useEffect(() => {
    if (lastSessionPropRef.current === sessionId) {
      return;
    }
    lastSessionPropRef.current = sessionId;
    lastExecutedScopeRef.current = null;
    setViewState({
      files: createInitialFilesState(sessionId),
      sessionChangedError: null,
    });
  }, [sessionId]);

  // Execute the active inFlight request exactly once per scope key
  useEffect(() => {
    const scope: RequestScope | null = state.inFlight;
    if (!scope || !canList || scope.sessionId !== sessionId) {
      return;
    }
    const scopeKey = `${scope.sessionId}|${scope.parentId ?? ""}|${scope.epoch}|${scope.cursor ?? ""}|${scope.kind}`;
    if (lastExecutedScopeRef.current === scopeKey) {
      return;
    }
    lastExecutedScopeRef.current = scopeKey;

    const applyOutcome = (
      outcome: { ok: true; data: unknown } | { ok: false; error: unknown },
    ) => {
      if (!mountedRef.current) {
        return;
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

    drivePortRef.current
      .listDirectory({
        ...scope.query,
        parentId: scope.parentId,
        cursor: scope.cursor,
        expectedSessionId: scope.sessionId,
      })
      .then(
        (data) => applyOutcome({ ok: true, data }),
        (error) => applyOutcome({ ok: false, error }),
      );
  }, [state.inFlight, canList, sessionId]);

  const collectionItems = useMemo(() => {
    const currentTime = now();
    return state.items.map((entry) => toCollectionEntry(entry, currentTime));
  }, [state.items, now]);

  const allSelected =
    state.items.length > 0 &&
    state.selectedIds.length === state.items.length &&
    state.items.every((item) => state.selectedIds.includes(item.id));

  const handleNavigateCrumb = (segment: BreadcrumbItem) => {
    updateFiles((prev) => {
      const idx = prev.breadcrumbs.findIndex((b) => b.id === segment.id);
      if (idx === -1 || idx === prev.breadcrumbs.length - 1) {
        return prev;
      }
      return beginDirectoryNavigation(prev, {
        parentId: segment.id,
        breadcrumbs: prev.breadcrumbs.slice(0, idx + 1),
      });
    });
  };

  const handleOpenEntry = (entry: CollectionEntry) => {
    if (entry.kind !== "folder") {
      return;
    }
    updateFiles((prev) =>
      beginDirectoryNavigation(prev, {
        parentId: entry.id,
        breadcrumbs: [...prev.breadcrumbs, { id: entry.id, name: entry.name }],
      }),
    );
  };

  const handleSelectEntry = (entryId: string, additive: boolean) => {
    updateFiles((prev) => selectFilesEntry(prev, entryId, additive));
  };

  const handleToggleSelectAll = () => {
    updateFiles((prev) => toggleSelectAllLoaded(prev));
  };

  const handleChangeViewMode = (mode: CollectionViewMode) => {
    updateFiles((prev) => setFilesViewMode(prev, mode));
  };

  const handleRetryInitial = () => {
    updateFiles((prev) => beginRetryInitial(prev));
  };

  const handleLoadMore = useCallback(() => {
    updateFiles((prev) => beginLoadMore(prev));
  }, [updateFiles]);

  useLayoutEffect(() => {
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    if (scroll) scroll.scrollTop = 0;
    if (focusAfterNavigation.current) {
      page.current?.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
      focusAfterNavigation.current = false;
    }
  }, [state.collectionEpoch]);

  useEffect(() => {
    if (state.paginationStatus !== "has_more") return;
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    const sentinel = tail.current;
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
    if (page.current) resize?.observe(page.current);
    return () => {
      scroll.removeEventListener("scroll", check);
      resize?.disconnect();
    };
  }, [state.paginationStatus, state.items, state.viewMode, handleLoadMore]);

  const detail = details?.sessionId === sessionId && details.epoch === state.collectionEpoch ? details : null;
  const openContext = context?.sessionId === sessionId && context.epoch === state.collectionEpoch ? context : null;
  const requestDetails = (entryId: string, anchor: HTMLElement) => {
    if (!drivePort.getEntry) return;
    const request = ++detailRequest.current;
    const epoch = state.collectionEpoch;
    setDetails({ entryId, sessionId, anchor, epoch, result: null });
    const current = () => mountedRef.current && detailRequest.current === request
      && collectionScope.current.sessionId === sessionId && collectionScope.current.epoch === epoch;
    const fail = (error: unknown) => {
      if (!current()) return;
      const parsed = parseDrivePortError(error);
      setDetails({ entryId, sessionId, anchor, epoch, result: { error: parsed } });
      if (parsed.code === "session_changed") onSessionChangedRef.current(parsed, sessionId);
    };
    void drivePort.getEntry({ entryId, expectedSessionId: sessionId }).then((output) => {
      if (!current()) return;
      const data = parseDriveDetail(output);
      if (!data || data.id !== entryId) {
        fail({ code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none" });
        return;
      }
      setDetails({ entryId, sessionId, anchor, epoch, result: { data } });
    }, fail);
  };

  const closeDetails = (restoreFocus: boolean) => {
    detailRequest.current += 1;
    setDetails(null);
    if (restoreFocus) queueMicrotask(() => {
      const target = detail?.anchor.isConnected ? detail.anchor : page.current?.querySelector<HTMLElement>("h1");
      target?.focus({ preventScroll: true });
    });
  };

  const changeQuery = (query: Partial<DriveQueryOptions>) => updateFiles((prev) => changeDriveQuery(prev, query));
  const compact = isCompactViewport && compactToolbar;
  const filters: DriveFilter[] = ["all", "folder", state.parentId === null ? "video" : "file"];

  const isRoot = state.parentId === null;
  const title = isRoot ? zhCN.files.title : state.breadcrumbs.at(-1)?.name ?? zhCN.files.title;
  const rootSummary = isRoot
    ? `${zhCN.files.rootLocation} · ${zhCN.files.itemCountText(state.items.length)}`
    : undefined;

  return (
    <div ref={page}>
      {compact && canList ? createPortal(<DriveSort compact query={state.query} onChange={changeQuery} />, compact) : null}
      <ContentHeader
        sortControl={!compact && canList ? <DriveSort compact={false} query={state.query} onChange={changeQuery} /> : undefined}
        breadcrumbs={state.breadcrumbs}
        rootSummary={rootSummary}
        viewMode={state.viewMode}
        selectedCount={state.selectedIds.length}
        allSelected={allSelected}
        totalLoadedCount={state.items.length}
        compactBreadcrumbs={isCompactViewport}
        labels={{
          title,
          breadcrumbNavLabel: zhCN.files.breadcrumbNavLabel,
          collapsedAncestorsLabel: zhCN.files.collapsedAncestorsLabel,
          collapsedMenuLabel: zhCN.files.collapsedMenuLabel,
          gridViewLabel: zhCN.files.gridViewLabel,
          listViewLabel: zhCN.files.listViewLabel,
          selectionCountText: zhCN.files.selectionCountText,
          toggleAllSelectionLabel: zhCN.files.toggleAllSelectionLabel,
        }}
        onNavigateCrumb={handleNavigateCrumb}
        onChangeViewMode={handleChangeViewMode}
        onToggleSelectAll={handleToggleSelectAll}
      />

      {canList ? <div className="mp-filter-chips" role="group" aria-label="筛选类别">
        {filters.map((filter) => <button type="button" className="mp-filter-chip mp-press" key={filter}
          aria-pressed={state.query.filterCategory === filter} onClick={() => changeQuery({ filterCategory: filter })}>
          {zhCN.files.filter[filter]}
        </button>)}
      </div> : null}

      {!canList ? (
        <EmptyState icon="alert" title={zhCN.files.loadErrorTitle} description={resolveMessage("ipc.unsupported_capability")} />
      ) : state.loadStatus === "loading" ? (
        <EmptyState
          icon="clock"
          title={zhCN.files.loadingTitle}
          description={zhCN.files.loadingDesc}
        />
      ) : state.loadStatus === "error" ? (
        <EmptyState
          icon="alert"
          title={zhCN.files.loadErrorTitle}
          description={resolveMessage(state.error?.messageKey ?? "drive.load_failed")}
          action={
            <div style={{ display: "inline-flex", gap: 10 }}>
              {state.error?.retry === "manual" || state.error?.code === "session_changed" ? (
                <Button variant="primary" onClick={handleRetryInitial}>
                  <Icon name="retry" size={16} />
                  <span>{state.error.code === "session_changed" ? zhCN.files.reloadInitial : zhCN.files.retryLoad}</span>
                </Button>
              ) : null}
              {state.parentId !== null ? (
                <Button
                  variant="secondary"
                  onClick={() =>
                    handleNavigateCrumb({ id: null, name: zhCN.files.rootAncestor })
                  }
                >
                  <span>{zhCN.files.backToRoot}</span>
                </Button>
              ) : null}
            </div>
          }
        />
      ) : state.loadStatus === "empty" ? (
        <EmptyState
          icon="folder"
          title={zhCN.files.emptyTitle}
          description={zhCN.files.emptyDesc}
          action={
            state.parentId !== null ? (
              <Button
                variant="secondary"
                onClick={() =>
                  handleNavigateCrumb({ id: null, name: zhCN.files.rootAncestor })
                }
              >
                <span>{zhCN.files.backToRoot}</span>
              </Button>
            ) : undefined
          }
        />
      ) : (
        <>
          <FileList
            items={collectionItems}
            selectedIds={state.selectedIds}
            viewMode={state.viewMode}
            labels={{
              collectionAriaLabel: zhCN.files.collectionAriaLabel,
              colName: zhCN.files.colName,
              colSize: zhCN.files.colSize,
              colModified: zhCN.files.colModified,
              folderKindLabel: zhCN.folderKindLabel,
            }}
            onSelect={handleSelectEntry}
            onOpen={handleOpenEntry}
            onTailFocus={handleLoadMore}
            onContext={(entry, anchor, x, y) => {
              if (state.selectedIds.length > 1 || (!drivePort.getEntry && !onDownload && entry.kind !== "folder")) return;
              setContext({ entry, sessionId, anchor, x, y, epoch: state.collectionEpoch });
            }}
          />

          <div ref={tail} data-pagination-status={state.paginationStatus}>
            {state.paginationStatus === "loading_more" ? <p className="mp-loading-tail">{zhCN.files.loadingMore}</p> : null}
            {state.error && ["append_error", "reload_required", "stopped_duplicate_cursor"].includes(state.paginationStatus) ? (
              <InlineNotice
                tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
                message={resolveMessage(state.error.messageKey)}
                action={state.paginationStatus === "reload_required" ? (
                  <Button variant="secondary" size="sm" onClick={handleRetryInitial}>{zhCN.files.reloadInitial}</Button>
                ) : state.paginationStatus === "append_error" && state.error.retry === "manual" ? (
                  <Button variant="secondary" size="sm" onClick={() => updateFiles((prev) => beginLoadMore(prev, true))}>
                    {zhCN.files.retryAppend}
                  </Button>
                ) : undefined}
              />
            ) : null}
          </div>
        </>
      )}
      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" || state.loadStatus === "empty" ? zhCN.files.loadedCount(state.items.length) : ""}
      </div>
      {(drivePort.getEntry && state.selectedIds.length === 1) || (onDownload && state.selectedIds.length > 0) ? (
        <div className="mp-selection-bar mp-glass">
          {drivePort.getEntry && state.selectedIds.length === 1 ? (
            <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.details}
              title={zhCN.files.details} onClick={(event) => requestDetails(state.selectedIds[0]!, event.currentTarget)}>
              <Icon name="doc" />
            </Button>
          ) : null}
          {onDownload ? (
            <Button className="mp-detail-action" variant="secondary" aria-label={zhCN.files.download}
              title={zhCN.files.download}
              onClick={() => onDownload(state.items.filter((item) => state.selectedIds.includes(item.id)))}>
              <Icon name="download" />
            </Button>
          ) : null}
        </div>
      ) : null}
      {openContext ? (
        <DriveMenu className="mp-context-menu" label="条目操作" anchor={openContext.anchor}
          position={{
            left: Math.min(openContext.x, window.innerWidth - 223),
            top: Math.min(
              openContext.y,
              window.innerHeight - (
                ((openContext.entry.kind === "folder" ? 1 : 0) + (drivePort.getEntry ? 1 : 0) + (onDownload ? 1 : 0)) * 36 + 13
              ),
            ),
          }}
          onClose={(restore) => {
            if (restore) openContext.anchor.focus({ preventScroll: true });
            setContext(null);
          }}>
          {openContext.entry.kind === "folder" ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              focusAfterNavigation.current = true;
              handleOpenEntry(openContext.entry);
            }}>打开</button>
          ) : null}
          {drivePort.getEntry ? (
            <button type="button" role="menuitem" onClick={() => {
              setContext(null);
              requestDetails(openContext.entry.id, openContext.anchor);
            }}>{zhCN.files.details}</button>
          ) : null}
          {onDownload ? (
            <button type="button" role="menuitem" onClick={() => {
              const entry = state.items.find((item) => item.id === openContext.entry.id);
              openContext.anchor.focus({ preventScroll: true });
              setContext(null);
              if (entry) onDownload([entry]);
            }}>{zhCN.files.download}</button>
          ) : null}
        </DriveMenu>
      ) : null}
      {detail ? (
        <DriveDetails result={detail.result} now={now} close={() => closeDetails(true)}
          retry={() => requestDetails(detail.entryId, detail.anchor)}
          navigate={(path) => {
            closeDetails(false);
            focusAfterNavigation.current = true;
            updateFiles((prev) => beginDirectoryNavigation(prev, { parentId: path.at(-1)!.id, breadcrumbs: path }));
          }} />
      ) : null}
    </div>
  );
}
