import { useEffect, useMemo, useRef, useState } from "react";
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
  selectFilesEntry,
  setFilesViewMode,
  settleFilesRequest,
  toggleSelectAllLoaded,
} from "./reducer";
import type { DrivePort, DrivePortError, FilesState, RequestScope } from "./types";

const systemNow = () => new Date();

export interface FilesPageProps {
  sessionId: string;
  drivePort: DrivePort;
  now?: () => Date;
  rootResetSignal: number;
  onSessionChanged: (error: DrivePortError) => void;
  onDirectoryKeyChange?: (transitionKey: string) => void;
}

export function FilesPage({
  sessionId,
  drivePort,
  now = systemNow,
  rootResetSignal,
  onSessionChanged,
  onDirectoryKeyChange,
}: FilesPageProps) {
  const [viewState, setViewState] = useState<{
    files: FilesState;
    sessionChangedError: DrivePortError | null;
  }>(() => ({
    files: createInitialFilesState(sessionId),
    sessionChangedError: null,
  }));
  const state = viewState.files;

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

  const updateFiles = (updater: (prev: FilesState) => FilesState) => {
    setViewState((prev) => {
      const next = updater(prev.files);
      return next === prev.files ? prev : { ...prev, files: next };
    });
  };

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
    if (viewState.sessionChangedError) {
      onSessionChangedRef.current(viewState.sessionChangedError);
    }
  }, [viewState.sessionChangedError]);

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
    if (!scope) {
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
              ? settled.state.error
              : prev.sessionChangedError,
        };
      });
    };

    drivePortRef.current
      .listDirectory({
        parentId: scope.parentId,
        cursor: scope.cursor,
        expectedSessionId: scope.sessionId,
      })
      .then(
        (data) => applyOutcome({ ok: true, data }),
        (error) => applyOutcome({ ok: false, error }),
      );
  }, [state.inFlight]);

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

  const handleLoadMore = () => {
    updateFiles((prev) => beginLoadMore(prev));
  };

  const isRoot = state.parentId === null;
  const title = isRoot ? zhCN.files.title : state.breadcrumbs.at(-1)?.name ?? zhCN.files.title;
  const rootSummary = isRoot
    ? `${zhCN.files.rootLocation} · ${zhCN.files.itemCountText(state.items.length)}`
    : undefined;

  return (
    <div>
      <ContentHeader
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

      <div className="mp-collection-reserve" aria-hidden="true" />

      {state.loadStatus === "loading" ? (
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
              <Button variant="primary" onClick={handleRetryInitial}>
                <Icon name="retry" size={16} />
                <span>{zhCN.files.retryLoad}</span>
              </Button>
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
          {state.paginationStatus === "append_error" && state.error ? (
            <InlineNotice
              tone="error"
              message={resolveMessage(state.error.messageKey, zhCN.errors["drive.append_failed"])}
              action={
                <Button variant="secondary" size="sm" onClick={handleLoadMore}>
                  <Icon name="retry" size={14} />
                  <span>{zhCN.files.retryAppend}</span>
                </Button>
              }
            />
          ) : null}

          {state.paginationStatus === "stopped_duplicate_cursor" ? (
            <InlineNotice
              tone="warning"
              message={resolveMessage("drive.duplicate_cursor")}
            />
          ) : null}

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
          />

          <div className="mp-pagination-footer">
            <span className="mp-pagination-status" data-pagination-status={state.paginationStatus}>
              {state.paginationStatus === "exhausted"
                ? zhCN.files.allLoadedText
                : state.paginationStatus === "loading_more"
                  ? zhCN.files.loadingMore
                  : ""}
            </span>

            {state.paginationStatus === "has_more" || state.paginationStatus === "loading_more" ? (
              <Button
                variant="secondary"
                size="md"
                disabled={state.paginationStatus === "loading_more"}
                onClick={handleLoadMore}
              >
                {state.paginationStatus === "loading_more"
                  ? zhCN.files.loadingMore
                  : zhCN.files.loadMore}
              </Button>
            ) : null}
          </div>
        </>
      )}
    </div>
  );
}
