import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import {
  BatchResultNotice,
  Button,
  Dialog,
  EmptyState,
  FileList,
  FolderPickerDialog,
  Icon,
  InlineNotice,
  SelectionCount,
  TrashHeaderTools,
} from "../../components";
import { newRequestId } from "../../domain/id";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { toTrashCollectionEntry } from "./format";
import {
  applyTrashDeleteResult,
  applyTrashEmptyResult,
  beginTrashLoadMore,
  beginTrashRetryInitial,
  createInitialTrashState,
  parseTrashPortError,
  selectTrashEntry,
  setTrashViewMode,
  settleTrashRequest,
  toggleSelectAllTrash,
} from "./reducer";
import type { TrashPort, TrashState } from "./types";
import type { BatchItemResult, DrivePortError } from "../../domain/drive";

const systemNow = () => new Date();

export interface TrashPageProps {
  sessionId: string;
  trashPort: TrashPort;
  canList?: boolean;
  /** drive_list_folders port for the repick-restore flow (move subtree rules do not apply). */
  listFolders?: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: { id: string; name: string }[]; nextCursor: string | null }>;
  now?: () => Date;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  /** Bumped after restore/delete so the files page re-reads its current directory. */
  onContentRevision?: () => void;
  onPublishFeedback?: (message: string, icon?: "check" | "alert") => void;
}

type TrashActionKind = "restore" | "delete" | "empty";

interface MissingParentNotice {
  entryIds: string[];
  originalPathLabel: string;
}

interface ConfirmState {
  mode: "delete_selected" | "empty_all";
  count: number;
  confirmationToken: string;
  selection: string;
  origin: HTMLElement | null;
}

interface BatchPanelState {
  kind: TrashActionKind;
  results: BatchItemResult[];
  receipt: string | null;
}

export function TrashPage({
  sessionId,
  trashPort,
  canList = true,
  listFolders,
  now = systemNow,
  onSessionChanged,
  onContentRevision,
  onPublishFeedback,
}: TrashPageProps) {
  const [viewState, setViewState] = useState<{
    trash: TrashState;
    sessionChangedError: { error: DrivePortError; epoch: number } | null;
  }>(() => ({
    trash: createInitialTrashState(sessionId),
    sessionChangedError: null,
  }));
  const state = viewState.trash;
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const [missingParent, setMissingParent] = useState<MissingParentNotice | null>(null);
  const [repick, setRepick] = useState<MissingParentNotice | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [batch, setBatch] = useState<BatchPanelState | null>(null);
  const mountedRef = useRef(true);
  const trashPortRef = useRef(trashPort);
  trashPortRef.current = trashPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const onContentRevisionRef = useRef(onContentRevision);
  onContentRevisionRef.current = onContentRevision;
  const lastExecutedScopeRef = useRef<string | null>(null);
  const lastSessionPropRef = useRef<string>(sessionId);
  const lastActionRef = useRef<{ kind: TrashActionKind; ids: string[]; targetFolderId: string | null; origin: HTMLElement | null } | null>(null);
  const lastRestoreTargetRef = useRef<string | null>(null);

  const canRestore = Boolean(trashPort.restore);
  const canDelete = Boolean(trashPort.issueConfirmation && trashPort.deletePermanently);
  const canEmpty = Boolean(trashPort.issueConfirmation && trashPort.empty);

  const updateTrash = useCallback((updater: (prev: TrashState) => TrashState) => {
    setViewState((prev) => {
      const next = updater(prev.trash);
      return next === prev.trash ? prev : { ...prev, trash: next };
    });
  }, []);

  const showToast = useCallback((message: string, icon: "check" | "alert" = "check") => {
    onPublishFeedback?.(message, icon);
  }, [onPublishFeedback]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // Reset if sessionId prop changes cleanly (TrashPage is keyed by sessionId, defensive fallback)
  useEffect(() => {
    if (lastSessionPropRef.current === sessionId) {
      return;
    }
    lastSessionPropRef.current = sessionId;
    lastExecutedScopeRef.current = null;
    setViewState({
      trash: createInitialTrashState(sessionId),
      sessionChangedError: null,
    });
    setMissingParent(null);
    setRepick(null);
    setConfirm(null);
    setBatch(null);
  }, [sessionId]);

  useEffect(() => {
    const notice = viewState.sessionChangedError;
    if (notice && notice.epoch === state.requestEpoch && state.sessionId === sessionId) {
      onSessionChangedRef.current(notice.error, state.sessionId);
    }
  }, [viewState.sessionChangedError, state.requestEpoch, state.sessionId, sessionId]);

  // Execute the active inFlight request exactly once per scope key
  useEffect(() => {
    const scope = state.inFlight;
    if (!scope || !canList || scope.sessionId !== sessionId) {
      return;
    }
    const scopeKey = `${scope.sessionId}|${scope.epoch}|${scope.cursor ?? ""}|${scope.kind}`;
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
      setViewState((prev) => {
        const settled = settleTrashRequest(prev.trash, scope, outcome);
        if (settled.state === prev.trash && !settled.notifySessionChanged) {
          return prev;
        }
        return {
          trash: settled.state,
          sessionChangedError:
            settled.notifySessionChanged && settled.state.error
              ? { error: settled.state.error, epoch: scope.epoch }
              : null,
        };
      });
    };

    trashPortRef.current
      .list({ cursor: scope.cursor ?? null, expectedSessionId: sessionId })
      .then(
        (output) => applyOutcome({ ok: true, data: output }),
        (error: unknown) => applyOutcome({ ok: false, error }),
      );
  }, [state.inFlight, state.requestEpoch, sessionId, canList]);

  const handleRetryInitial = useCallback(() => {
    updateTrash(beginTrashRetryInitial);
  }, [updateTrash]);

  const handleLoadMore = useCallback(() => {
    updateTrash((prev) => beginTrashLoadMore(prev));
  }, [updateTrash]);

  const handleSelectEntry = useCallback((entryId: string, additive: boolean) => {
    updateTrash((prev) => selectTrashEntry(prev, entryId, additive));
  }, [updateTrash]);

  const handleToggleSelectAll = useCallback(() => {
    updateTrash(toggleSelectAllTrash);
  }, [updateTrash]);

  const handleChangeViewMode = useCallback((viewMode: "grid" | "list") => {
    updateTrash((prev) => setTrashViewMode(prev, viewMode));
  }, [updateTrash]);

  const handleViewSwitchPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    event.currentTarget.style.setProperty("--mx", `${event.clientX - rect.left}px`);
    event.currentTarget.style.setProperty("--my", `${event.clientY - rect.top}px`);
  };

  const resolveWriteError = useCallback((error: unknown): DrivePortError => {
    const parsed = parseTrashPortError(error);
    if (parsed.code === "session_changed") {
      onSessionChangedRef.current(parsed, sessionId);
    }
    return parsed;
  }, [sessionId]);

  const handleUnknownOutcome = useCallback((parsed: DrivePortError) => {
    const action = lastActionRef.current;
    if (parsed.retry !== "reconcile" || !parsed.operationId || !action) {
      showToast(resolveMessage(parsed.messageKey), "alert");
      return;
    }
    const byId = new Map(viewState.trash.items.map((item) => [item.id, item.name]));
    const ids = action.kind === "empty" ? [""] : action.ids;
    const results: BatchItemResult[] = ids.map((id) => ({
      entryId: id,
      name: byId.get(id) ?? zhCN.trash.emptyTrashLabel,
      outcome: "unknown",
      operationId: parsed.operationId ?? null,
    }));
    setBatch({ kind: action.kind, results, receipt: parsed.operationId ?? null });
  }, [showToast, viewState.trash.items]);

  const refreshAfterMutation = useCallback(() => {
    updateTrash(beginTrashRetryInitial);
  }, [updateTrash]);

  const runRestore = useCallback((entryIds: string[], targetFolderId: string | null) => {
    if (!trashPortRef.current.restore || entryIds.length === 0) {
      return;
    }
    lastActionRef.current = { kind: "restore", ids: entryIds, targetFolderId, origin: null };
    lastRestoreTargetRef.current = targetFolderId;
    setBatch(null);
    trashPortRef.current
      .restore({ entryIds, targetFolderId, expectedSessionId: sessionId, requestId: newRequestId() })
      .then(
        (outcome) => {
          if (!mountedRef.current) return;
          if (outcome.status === "original_parent_missing") {
            setMissingParent({
              entryIds,
              originalPathLabel: outcome.originalPathLabel,
            });
            return;
          }
          const succeeded = outcome.results.filter((item) => item.outcome === "succeeded");
          const failed = outcome.results.filter((item) => item.outcome === "failed");
          const unknown = outcome.results.filter((item) => item.outcome === "unknown");
          setMissingParent(null);
          onContentRevisionRef.current?.();
          refreshAfterMutation();
          if (failed.length === 0 && unknown.length === 0) {
            showToast(zhCN.trash.restoredToast(succeeded.length));
            return;
          }
          const receipt = unknown[0]?.operationId ?? null;
          setBatch({ kind: "restore", results: outcome.results, receipt });
        },
        (error: unknown) => {
          if (!mountedRef.current) return;
          const parsed = resolveWriteError(error);
          if (parsed.code === "session_changed") return;
          handleUnknownOutcome(parsed);
        },
      );
  }, [sessionId, refreshAfterMutation, resolveWriteError, handleUnknownOutcome, showToast]);

  const issueConfirmation = useCallback((scope: { kind: "delete_selected"; targetIds: string[] } | { kind: "empty_all" }, origin: HTMLElement | null = null): Promise<void> => {
    if (!trashPortRef.current.issueConfirmation) {
      return Promise.resolve();
    }
    lastActionRef.current =
      scope.kind === "delete_selected"
        ? { kind: "delete", ids: scope.targetIds, targetFolderId: null, origin }
        : { kind: "empty", ids: [], targetFolderId: null, origin };
    const selection = viewState.trash.selectedIds.join("\u0000");
    return trashPortRef.current
      .issueConfirmation({ scope, expectedSessionId: sessionId })
      .then(
        (ticket) => {
          if (!mountedRef.current) return;
          if (ticket.scope.kind === "delete_selected") {
            setConfirm({
              mode: "delete_selected",
              count: ticket.scope.targetIds.length,
              confirmationToken: ticket.confirmationToken,
              selection,
              origin,
            });
          } else {
            setConfirm({
              mode: "empty_all",
              count: ticket.scope.discoveredTotalCount,
              confirmationToken: ticket.confirmationToken,
              selection,
              origin,
            });
          }
        },
        (error: unknown) => {
          if (!mountedRef.current) return;
          const parsed = resolveWriteError(error);
          if (parsed.code === "session_changed") return;
          if (parsed.code === "confirmation_invalidated") {
            showToast(resolveMessage(parsed.messageKey), "alert");
            refreshAfterMutation();
            return;
          }
          handleUnknownOutcome(parsed);
        },
      );
  }, [sessionId, resolveWriteError, handleUnknownOutcome, showToast, refreshAfterMutation, viewState.trash.selectedIds]);

  const startPermanentDelete = useCallback((entryIds: string[], origin: HTMLElement | null = null) => {
    if (!canDelete || entryIds.length === 0) return;
    void issueConfirmation({ kind: "delete_selected", targetIds: entryIds }, origin);
  }, [canDelete, issueConfirmation]);

  const startEmpty = useCallback((origin: HTMLElement | null = null) => {
    if (!canEmpty) return;
    void issueConfirmation({ kind: "empty_all" }, origin);
  }, [canEmpty, issueConfirmation]);

  const runPermanentDelete = useCallback((confirmationToken: string) => {
    if (!trashPortRef.current.deletePermanently) return;
    trashPortRef.current
      .deletePermanently({ confirmationToken, expectedSessionId: sessionId })
      .then(
        (outcome) => {
          if (!mountedRef.current) return;
          const failed = outcome.results.filter((item) => item.outcome === "failed");
          const unknown = outcome.results.filter((item) => item.outcome === "unknown");
          updateTrash((prev) =>
            applyTrashDeleteResult(prev, outcome.results, outcome.newScopeEpoch, outcome.remainingTotalCount),
          );
          onContentRevisionRef.current?.();
          if (failed.length === 0 && unknown.length === 0) {
            // T0: the rows disappear in place; no success capsule.
            return;
          }
          const receipt = unknown[0]?.operationId ?? null;
          setBatch({ kind: "delete", results: outcome.results, receipt });
        },
        (error: unknown) => {
          if (!mountedRef.current) return;
          const parsed = resolveWriteError(error);
          if (parsed.code === "session_changed") return;
          if (parsed.code === "confirmation_invalidated") {
            showToast(resolveMessage(parsed.messageKey), "alert");
            refreshAfterMutation();
            const previous = lastActionRef.current;
            if (previous && previous.ids.length) {
              void issueConfirmation({ kind: "delete_selected", targetIds: previous.ids }, previous.origin);
            }
            return;
          }
          handleUnknownOutcome(parsed);
        },
      );
  }, [sessionId, updateTrash, resolveWriteError, handleUnknownOutcome, showToast, refreshAfterMutation, issueConfirmation]);

  const runEmpty = useCallback((confirmationToken: string) => {
    if (!trashPortRef.current.empty) return;
    trashPortRef.current
      .empty({ confirmationToken, expectedSessionId: sessionId })
      .then(
        (outcome) => {
          if (!mountedRef.current) return;
          updateTrash((prev) => applyTrashEmptyResult(prev, outcome.newScopeEpoch));
          // T0: the empty state is the completion feedback.
        },
        (error: unknown) => {
          if (!mountedRef.current) return;
          const parsed = resolveWriteError(error);
          if (parsed.code === "session_changed") return;
          if (parsed.code === "confirmation_invalidated") {
            showToast(resolveMessage(parsed.messageKey), "alert");
            refreshAfterMutation();
            void issueConfirmation({ kind: "empty_all" }, lastActionRef.current?.origin ?? null);
            return;
          }
          handleUnknownOutcome(parsed);
        },
      );
  }, [sessionId, updateTrash, resolveWriteError, handleUnknownOutcome, showToast, refreshAfterMutation, issueConfirmation]);

  const submitConfirm = useCallback(() => {
    if (!confirm) return;
    const token = confirm.confirmationToken;
    setConfirm(null);
    if (confirm.mode === "delete_selected") {
      if (confirm.selection !== state.selectedIds.join("\u0000")) {
        showToast(resolveMessage("trash.confirmation_invalidated"), "alert");
        return;
      }
      runPermanentDelete(token);
    } else {
      runEmpty(token);
    }
  }, [confirm, runPermanentDelete, runEmpty, state.selectedIds, showToast]);

  const retryFailedBatch = useCallback((failed: readonly { entryId: string }[]) => {
    const ids = failed.map((item) => item.entryId);
    if (batch?.kind === "restore") {
      runRestore(ids, lastRestoreTargetRef.current);
    } else {
      startPermanentDelete(ids);
    }
  }, [batch, runRestore, startPermanentDelete]);

  const reconcileBatch = useCallback(() => {
    if (!batch?.receipt || !trashPortRef.current.reconcileMutation) return;
    const receipt = batch.receipt;
    trashPortRef.current
      .reconcileMutation({ mutationReceiptId: receipt, expectedSessionId: sessionId })
      .then(
        (outcome) => {
          if (!mountedRef.current) return;
          if (outcome.status === "resolved") {
            const succeeded = outcome.results.filter((item) => item.outcome === "succeeded").length;
            const failed = outcome.results.some((item) => item.outcome === "failed");
            setBatch(failed ? { kind: batch.kind, results: outcome.results, receipt: null } : null);
            refreshAfterMutation();
            onContentRevisionRef.current?.();
            if (batch.kind === "empty") {
              showToast(zhCN.trash.emptyTitle);
            } else if (!failed && succeeded > 0) {
              showToast(
                batch.kind === "restore"
                  ? zhCN.trash.restoredToast(succeeded)
                  : zhCN.trash.deletedToast(succeeded),
              );
            }
          } else {
            const receiptNow = outcome.results.find((item) => item.operationId)?.operationId ?? receipt;
            setBatch({ kind: batch.kind, results: outcome.results.length ? outcome.results : batch.results, receipt: receiptNow });
          }
        },
        (error: unknown) => {
          if (!mountedRef.current) return;
          const parsed = resolveWriteError(error);
          if (parsed.code === "session_changed") return;
          if (parsed.code === "operation_not_found") {
            setBatch(null);
            refreshAfterMutation();
          }
          showToast(resolveMessage(parsed.messageKey), "alert");
        },
      );
  }, [batch, sessionId, resolveWriteError, showToast, refreshAfterMutation]);

  useEffect(() => {
    if (state.paginationStatus !== "has_more") return;
    const scroll = page.current?.closest<HTMLElement>(".mp-content-scroll");
    const sentinel = tail.current;
    if (!scroll || !sentinel) return;
    const check = () => {
      if (
        scroll.clientHeight > 0 &&
        sentinel.getBoundingClientRect().top - scroll.getBoundingClientRect().bottom <=
          scroll.clientHeight
      ) {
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

  // Del key: permanent-delete confirmation for the current selection (M-03 selection-bar behavior)
  useEffect(() => {
    if (confirm || state.selectedIds.length === 0 || !canDelete) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA")) return;
      if (event.key === "Delete") {
        event.preventDefault();
        startPermanentDelete(state.selectedIds, null);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [confirm, state.selectedIds, canDelete, startPermanentDelete]);

  const collectionItems = useMemo(
    () => state.items.map((item) => toTrashCollectionEntry(item, now())),
    // now() is intentionally unstable per render; the mapping depends only on items
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [state.items],
  );

  const selectionBarOpen = state.selectedIds.length > 0 && (canRestore || canDelete);
  const canEmptyNow =
    canEmpty && state.loadStatus === "ready" && state.discoveredTotalCount > 0;

  const resolveAppendAction = () => {
    if (state.paginationStatus === "reload_required") {
      return (
        <Button variant="secondary" size="sm" onClick={handleRetryInitial}>
          {zhCN.files.reloadInitial}
        </Button>
      );
    }
    if (state.paginationStatus === "append_error" && state.error?.retry === "manual") {
      return (
        <Button
          variant="secondary"
          size="sm"
          onClick={() => updateTrash((prev) => beginTrashLoadMore(prev, true))}
        >
          {zhCN.files.retryAppend}
        </Button>
      );
    }
    return undefined;
  };

  return (
    <div ref={page} className="mp-page">
      <div className="mp-content-header">
        <div className="mp-content-title-row">
          <div className="mp-content-title-group">
            <h1 className="mp-page-title" tabIndex={-1}>{zhCN.trash.title}</h1>
            <div
              className="mp-view-toggle mp-lit"
              role="group"
              aria-label={`${zhCN.files.gridViewLabel} / ${zhCN.files.listViewLabel}`}
              onPointerMove={handleViewSwitchPointerMove}
            >
              <button
                type="button"
                className="mp-view-toggle-btn"
                aria-label={zhCN.files.gridViewLabel}
                aria-pressed={state.viewMode === "grid"}
                onClick={() => handleChangeViewMode("grid")}
              >
                <Icon name="grid" size={20} />
              </button>
              <button
                type="button"
                className="mp-view-toggle-btn"
                aria-label={zhCN.files.listViewLabel}
                aria-pressed={state.viewMode === "list"}
                onClick={() => handleChangeViewMode("list")}
              >
                <Icon name="list" size={20} />
              </button>
            </div>
          </div>

          {state.selectedIds.length > 0 && state.items.length > 0 ? (
            <div className="mp-selection-header">
              <SelectionCount count={state.selectedIds.length} text={zhCN.files.selectionCountText(state.selectedIds.length)} />
              <button
                type="button"
                className="mp-selection-toggle mp-press"
                aria-label={zhCN.files.toggleAllSelectionLabel(
                  state.selectedIds.length === state.items.length &&
                    state.items.every((item) => state.selectedIds.includes(item.id)),
                )}
                title={zhCN.files.toggleAllSelectionLabel(
                  state.selectedIds.length === state.items.length &&
                    state.items.every((item) => state.selectedIds.includes(item.id)),
                )}
                onClick={handleToggleSelectAll}
              >
                <Icon name="minus-circle" size={20} />
              </button>
            </div>
          ) : null}
        </div>
      </div>

      {canList ? (
        <div className="mp-trash-tools-row">
          <TrashHeaderTools
            countText={zhCN.trash.countText(state.discoveredTotalCount)}
            refreshLabel={zhCN.trash.refreshLabel}
            emptyLabel={zhCN.trash.emptyTrashLabel}
            emptyDisabled={!canEmptyNow}
            onRefresh={handleRetryInitial}
            onEmpty={canEmpty ? (origin) => startEmpty(origin) : undefined}
          />
        </div>
      ) : null}

      {canList ? (
        <>
          {missingParent ? (
            <InlineNotice
              tone="warning"
              message={zhCN.trash.originalParentMissingDesc(missingParent.originalPathLabel)}
              action={
                <Button variant="secondary" size="sm" onClick={() => setRepick(missingParent)}>
                  {zhCN.trash.repickRestoreLabel}
                </Button>
              }
            />
          ) : null}

          {state.loadStatus === "loading" ? (
            <EmptyState
              icon="clock"
              title={zhCN.files.loadingTitle}
              description={zhCN.files.loadingDesc}
            />
          ) : state.loadStatus === "error" ? (
            <EmptyState
              icon="alert"
              title={zhCN.trash.loadErrorTitle}
              description={resolveMessage(state.error?.messageKey ?? "trash.load_failed")}
              action={
                state.error?.retry === "manual" || state.error?.code === "session_changed" ? (
                  <Button variant="primary" onClick={handleRetryInitial}>
                    <Icon name="retry" size={16} />
                    <span>{zhCN.files.retryLoad}</span>
                  </Button>
                ) : undefined
              }
            />
          ) : state.loadStatus === "empty" ? (
            <EmptyState
              icon="trash"
              title={zhCN.trash.emptyTitle}
              description={zhCN.trash.emptyDesc}
            />
          ) : (
            <>
              <FileList
                items={collectionItems}
                selectedIds={state.selectedIds}
                viewMode={state.viewMode}
                labels={{
                  collectionAriaLabel: zhCN.trash.collectionAriaLabel,
                  colName: zhCN.trash.colName,
                  colSize: zhCN.trash.colSize,
                  colModified: zhCN.trash.colDeletedAt,
                  folderKindLabel: zhCN.folderKindLabel,
                  starredLabel: zhCN.files.starredLabel,
                }}
                onSelect={handleSelectEntry}
                onOpen={() => undefined}
                onTailFocus={handleLoadMore}
                rowActions={(entry) => {
                  const item = state.items.find((candidate) => candidate.id === entry.id);
                  if (!item || state.viewMode !== "list") return null;
                  return (
                    <>
                      {canRestore ? (
                        <button
                          type="button"
                          className="mp-trash-inline-btn"
                          onClick={() => runRestore([item.id], null)}
                        >
                          {zhCN.trash.restoreThisFileLabel}
                        </button>
                      ) : null}
                      {canDelete ? (
                        <button
                          type="button"
                          className="mp-trash-inline-btn mp-trash-inline-btn--danger"
                          onClick={(event) => startPermanentDelete([item.id], event.currentTarget)}
                        >
                          {zhCN.trash.deleteThisItemLabel}
                        </button>
                      ) : null}
                    </>
                  );
                }}
              />

              <div ref={tail} data-pagination-status={state.paginationStatus}>
                {state.paginationStatus === "loading_more" ? (
                  <p className="mp-loading-tail">{zhCN.files.loadingMore}</p>
                ) : null}
                {state.error &&
                ["append_error", "reload_required", "stopped_duplicate_cursor"].includes(
                  state.paginationStatus,
                ) ? (
                  <InlineNotice
                    tone={state.paginationStatus === "stopped_duplicate_cursor" ? "warning" : "error"}
                    message={resolveMessage(state.error.messageKey)}
                    action={resolveAppendAction()}
                  />
                ) : null}
              </div>
            </>
          )}
        </>
      ) : (
        <EmptyState
          icon="alert"
          title={zhCN.trash.loadErrorTitle}
          description={resolveMessage("ipc.unsupported_capability")}
        />
      )}

      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" || state.loadStatus === "empty"
          ? zhCN.trash.loadedCount(state.items.length)
          : ""}
      </div>

      <div className="mp-selection-bar mp-glass" data-open={selectionBarOpen}
        aria-hidden={!selectionBarOpen} inert={!selectionBarOpen}>
          {canRestore ? (
            <Button
              className="mp-detail-action"
              variant="secondary"
              onClick={() => runRestore(state.selectedIds, null)}
            >
              <Icon name="restore" size={18} />
              <span>{zhCN.trash.restoreLabel}</span>
            </Button>
          ) : null}
          {canDelete ? (
            <Button
              className="mp-detail-action"
              variant="secondary"
              onClick={(event) => startPermanentDelete(state.selectedIds, event.currentTarget)}
            >
              <Icon name="trash" size={18} />
              <span>{zhCN.trash.deletePermanentlyLabel}</span>
            </Button>
          ) : null}
      </div>

      {repick && listFolders ? (
        <FolderPickerDialog
          open
          mode="copy"
          allowRoot={false}
          sourceIds={[]}
          sessionId={sessionId}
          originElement={null}
          labels={{
            title: zhCN.trash.pickerTitle,
            rootLabel: zhCN.files.rootAncestor,
            backLabel: zhCN.files.pickerBackLabel,
            currentLocationLabel: zhCN.files.pickerCurrentLocationLabel,
            loadingLabel: zhCN.files.pickerLoadingLabel,
            emptyLabel: zhCN.files.pickerEmptyLabel,
            retryLabel: zhCN.files.pickerRetryLabel,
            reloadLabel: zhCN.files.pickerReloadLabel,
            confirmLabel: zhCN.files.pickerConfirmRestoreLabel,
            cancelLabel: zhCN.files.cancelLabel,
          }}
          listFolders={listFolders}
          resolveError={(error) => {
            const parsed = parseTrashPortError(error);
            if (parsed.code === "session_changed") {
              onSessionChangedRef.current(parsed, sessionId);
            }
            return parsed.retry === "none" ? { retry: "none" } : { retry: "manual" };
          }}
          onClose={() => setRepick(null)}
          onConfirm={(target) => {
            setRepick(null);
            runRestore(repick.entryIds, target.id);
          }}
        />
      ) : null}

      {confirm ? (
        <Dialog
          open
          labelledBy="trash-confirm-title"
          className={`mp-confirm-dialog mp-confirm-dialog--${confirm.mode}`}
          originElement={confirm.origin}
          onClose={() => setConfirm(null)}
        >
          <header className="mp-dialog-header">
            <h2 id="trash-confirm-title">
              {confirm.mode === "delete_selected"
                ? zhCN.trash.permanentDeleteConfirmTitle
                : zhCN.trash.emptyConfirmTitle}
            </h2>
          </header>
          <div className="mp-dialog-body">
            <p className="mp-dialog-desc">
              {confirm.mode === "delete_selected"
                ? zhCN.trash.permanentDeleteConfirmBody(confirm.count)
                : zhCN.trash.emptyConfirmBody(confirm.count)}
            </p>
          </div>
          <footer className="mp-dialog-footer">
            <Button variant="secondary" data-dialog-cancel>
              {zhCN.files.cancelLabel}
            </Button>
            <Button variant="primary" className="mp-btn-danger-solid" onClick={submitConfirm}>
              {confirm.mode === "delete_selected"
                ? zhCN.trash.confirmPermanentDeleteLabel
                : zhCN.trash.confirmEmptyLabel}
            </Button>
          </footer>
        </Dialog>
      ) : null}

      {batch ? (
        <BatchResultNotice
          results={batch.results}
          groupSucceededLabel={zhCN.files.batchSucceededLabel}
          groupFailedLabel={zhCN.files.batchFailedLabel}
          groupUnknownLabel={zhCN.files.batchUnknownLabel}
          retryFailedLabel={zhCN.files.retryFailedLabel}
          reconcileLabel={zhCN.files.reconcileLabel}
          closeLabel={zhCN.files.closeLabel}
          onRetryFailed={batch.kind === "restore" || (batch.kind === "delete" && canDelete) ? retryFailedBatch : undefined}
          onReconcile={batch.receipt ? reconcileBatch : undefined}
          onClose={() => setBatch(null)}
        />
      ) : null}

    </div>
  );
}
