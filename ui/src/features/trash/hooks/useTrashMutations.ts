import { useCallback, useEffect, useRef, type RefObject } from "react";
import { newRequestId } from "../../../domain/id";
import { watchLoadMoreSentinel } from "../../../components/loadMoreSentinel";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { BatchItemResult, DrivePortError } from "../../../domain/drive";
import { driveSpaceCode, type DriveSpaceCode } from "../../../domain/driveSpace";
import {
  applyTrashDeleteResult,
  applyTrashEmptyResult,
  beginTrashRefresh,
  beginTrashRetryInitial,
  parseTrashPortError,
  removeTrashEntries,
  restoreTrashEntries,
} from "../state/reducer";
import type {
  BatchPanelState,
  ConfirmState,
  MissingParentNotice,
  TrashActionKind,
  TrashPort,
  TrashState,
} from "../state/types";

export interface TrashMutationsArgs {
  sessionId: string;
  active: boolean;
  viewState: { trash: TrashState; sessionChangedError: { error: DrivePortError; epoch: number } | null };
  state: TrashState;
  confirm: ConfirmState | null;
  batch: BatchPanelState | null;
  canDelete: boolean;
  canEmpty: boolean;
  page: RefObject<HTMLDivElement | null>;
  tail: RefObject<HTMLDivElement | null>;
  trashPortRef: RefObject<TrashPort>;
  mountedRef: RefObject<boolean>;
  onSessionChangedRef: RefObject<(error: DrivePortError, expectedSessionId: string) => void>;
  onContentRevisionRef: RefObject<(() => void) | undefined>;
  lastActionRef: RefObject<{ kind: TrashActionKind; ids: string[]; targetFolderId: string | null; origin: HTMLElement | null } | null>;
  lastRestoreTargetRef: RefObject<string | null>;
  noteSelfChange: () => void;
  updateTrash: (updater: (prev: TrashState) => TrashState) => void;
  showToast: (message: string) => void;
  showError: (message: string) => void;
  clearError: () => void;
  setMissingParent: (value: MissingParentNotice | null) => void;
  setConfirm: (value: ConfirmState | null) => void;
  setBatch: (value: BatchPanelState | null) => void;
  setSpaceRefusal: (value: DriveSpaceCode | null) => void;
  handleLoadMore: () => void;
}

export function useTrashMutations({
  sessionId,
  active,
  viewState,
  state,
  confirm,
  batch,
  canDelete,
  canEmpty,
  page,
  tail,
  trashPortRef,
  mountedRef,
  onSessionChangedRef,
  onContentRevisionRef,
  lastActionRef,
  lastRestoreTargetRef,
  noteSelfChange,
  updateTrash,
  showToast,
  showError,
  clearError,
  setMissingParent,
  setConfirm,
  setBatch,
  setSpaceRefusal,
  handleLoadMore,
}: TrashMutationsArgs) {
  const batchKey = useRef(0);
  const resolveWriteError = useCallback((error: unknown): DrivePortError => {
    const parsed = parseTrashPortError(error);
    if (parsed.code === "session_changed") {
      onSessionChangedRef.current(parsed, sessionId);
    }
    return parsed;
  }, [sessionId]);

  const handleUnknownOutcome = useCallback((parsed: DrivePortError) => {
    const spaceCode = driveSpaceCode(parsed);
    if (spaceCode) {
      setSpaceRefusal(spaceCode);
      return;
    }
    const action = lastActionRef.current;
    if (parsed.retry !== "reconcile" || !parsed.operationId || !action) {
      showError(resolveMessage(parsed.messageKey));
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
    setBatch({ key: ++batchKey.current, kind: action.kind, results, receipt: parsed.operationId ?? null });
  }, [setSpaceRefusal, showError, viewState.trash.items]);

  const refreshAfterMutation = useCallback(() => {
    updateTrash(beginTrashRetryInitial);
  }, [updateTrash]);

  const refreshSnapshotAfterMutation = useCallback(() => {
    // STU-B04: page-one reads replace the persisted snapshot; keep the settled
    // optimistic rows painted while that silent refresh saves the new page.
    updateTrash((prev) => beginTrashRefresh(prev, true));
  }, [updateTrash]);

  const runRestore = useCallback((entryIds: string[], targetFolderId: string | null) => {
    if (!trashPortRef.current.restore || entryIds.length === 0) {
      return;
    }
    lastActionRef.current = { kind: "restore", ids: entryIds, targetFolderId, origin: null };
    lastRestoreTargetRef.current = targetFolderId;
    setBatch(null);
    setSpaceRefusal(null);
    const originals = state.items.flatMap((item, optimisticIndex) =>
      entryIds.includes(item.id) ? [{ ...item, optimisticIndex }] : []);
    updateTrash((prev) => removeTrashEntries(prev, entryIds));
    noteSelfChange();
    trashPortRef.current
      .restore({ entryIds, targetFolderId, expectedSessionId: sessionId, requestId: newRequestId() })
      .then(
        (outcome) => {
          if (!mountedRef.current) return;
          if (outcome.status === "original_parent_missing") {
            updateTrash((prev) => restoreTrashEntries(prev, originals));
            setMissingParent({
              entryIds,
              originalPathLabel: outcome.originalPathLabel,
            });
            return;
          }
          const succeeded = outcome.results.filter((item) => item.outcome === "succeeded");
          const failed = outcome.results.filter((item) => item.outcome === "failed");
          const unknown = outcome.results.filter((item) => item.outcome === "unknown");
          if (failed.length) updateTrash((prev) => restoreTrashEntries(prev, originals.filter((item) => failed.some((result) => result.entryId === item.id))));
          setMissingParent(null);
          onContentRevisionRef.current?.();
          refreshSnapshotAfterMutation();
          if (failed.length === 0 && unknown.length === 0) {
            showToast(zhCN.trash.restoredToast(succeeded.length));
            return;
          }
          const receipt = unknown[0]?.operationId ?? null;
          setBatch({ key: ++batchKey.current, kind: "restore", results: outcome.results, receipt });
        },
        (error: unknown) => {
          if (!mountedRef.current) return;
          const parsed = resolveWriteError(error);
          if (parsed.code === "session_changed") return;
          if (parsed.retry !== "reconcile") updateTrash((prev) => restoreTrashEntries(prev, originals));
          handleUnknownOutcome(parsed);
        },
      );
  }, [sessionId, state.items, updateTrash, noteSelfChange, refreshSnapshotAfterMutation, resolveWriteError, handleUnknownOutcome, showToast, showError, setSpaceRefusal]);

  const issueConfirmation = useCallback((scope: { kind: "delete_selected"; targetIds: string[] } | { kind: "empty_all" }, origin: HTMLElement | null = null): Promise<void> => {
    if (!trashPortRef.current.issueConfirmation) {
      return Promise.resolve();
    }
    lastActionRef.current =
      scope.kind === "delete_selected"
        ? { kind: "delete", ids: scope.targetIds, targetFolderId: null, origin }
        : { kind: "empty", ids: [], targetFolderId: null, origin };
    const selection = viewState.trash.selectedIds.join("\u0000");
    setSpaceRefusal(null);
    return trashPortRef.current
      .issueConfirmation({ scope, expectedSessionId: sessionId })
      .then(
        (ticket) => {
          if (!mountedRef.current) return;
          if (ticket.scope.kind === "delete_selected") {
            const { targetIds } = ticket.scope;
            const [only] = targetIds.length === 1 ? state.items.filter((item) => item.id === targetIds[0]) : [];
            setConfirm({
              mode: "delete_selected",
              count: targetIds.length,
              name: only?.name ?? null,
              confirmationToken: ticket.confirmationToken,
              selection,
              origin,
            });
          } else {
            setConfirm({
              mode: "empty_all",
              count: ticket.scope.discoveredTotalCount,
              name: null,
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
            showError(resolveMessage(parsed.messageKey));
            refreshAfterMutation();
            return;
          }
          handleUnknownOutcome(parsed);
        },
      );
  }, [sessionId, resolveWriteError, handleUnknownOutcome, showError, refreshAfterMutation, viewState.trash.selectedIds, state.items, setSpaceRefusal]);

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
    const action = lastActionRef.current;
    const originals = state.items.flatMap((item, optimisticIndex) =>
      action?.ids.includes(item.id) ? [{ ...item, optimisticIndex }] : []);
    setSpaceRefusal(null);
    if (action?.ids.length) updateTrash((prev) => removeTrashEntries(prev, action.ids));
    noteSelfChange();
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
          refreshSnapshotAfterMutation();
          onContentRevisionRef.current?.();
          if (failed.length === 0 && unknown.length === 0) {
            // T0: the rows disappear in place; no success capsule.
            return;
          }
          const receipt = unknown[0]?.operationId ?? null;
          setBatch({ key: ++batchKey.current, kind: "delete", results: outcome.results, receipt });
        },
        (error: unknown) => {
          if (!mountedRef.current) return;
          const parsed = resolveWriteError(error);
          if (parsed.code === "session_changed") return;
          if (parsed.retry !== "reconcile") updateTrash((prev) => restoreTrashEntries(prev, originals));
          if (parsed.code === "confirmation_invalidated") {
            showError(resolveMessage(parsed.messageKey));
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
  }, [sessionId, state.items, updateTrash, noteSelfChange, refreshSnapshotAfterMutation, resolveWriteError, handleUnknownOutcome, showError, refreshAfterMutation, issueConfirmation, setSpaceRefusal]);

  const runEmpty = useCallback((confirmationToken: string) => {
    if (!trashPortRef.current.empty) return;
    setSpaceRefusal(null);
    noteSelfChange();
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
            showError(resolveMessage(parsed.messageKey));
            refreshAfterMutation();
            void issueConfirmation({ kind: "empty_all" }, lastActionRef.current?.origin ?? null);
            return;
          }
          handleUnknownOutcome(parsed);
        },
      );
  }, [sessionId, updateTrash, noteSelfChange, resolveWriteError, handleUnknownOutcome, showError, refreshAfterMutation, issueConfirmation, setSpaceRefusal]);

  const submitConfirm = useCallback(() => {
    if (!confirm) return;
    const token = confirm.confirmationToken;
    clearError();
    setConfirm(null);
    if (confirm.mode === "delete_selected") {
      if (confirm.selection !== state.selectedIds.join("\u0000")) {
        showError(resolveMessage("trash.confirmation_invalidated"));
        return;
      }
      runPermanentDelete(token);
    } else {
      runEmpty(token);
    }
  }, [confirm, runPermanentDelete, runEmpty, state.selectedIds, showError, clearError]);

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
            setBatch(failed ? { key: batch.key, kind: batch.kind, results: outcome.results, receipt: null } : null);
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
            setBatch({ key: batch.key, kind: batch.kind, results: outcome.results.length ? outcome.results : batch.results, receipt: receiptNow });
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
          showError(resolveMessage(parsed.messageKey));
        },
      );
  }, [batch, sessionId, resolveWriteError, showToast, showError, refreshAfterMutation]);

  useEffect(() => {
    if (!active || state.paginationStatus !== "has_more") return;
    return watchLoadMoreSentinel(page.current, tail.current, handleLoadMore) ?? undefined;
  }, [active, state.paginationStatus, state.items, state.viewMode, handleLoadMore]);

  // CONS-R5: the Delete → 永久删除 keyboard contract now lives on the list (TrashPage FileList
  // onDeleteKey → startPermanentDelete). The window-level listener is removed so the key fires once.

  return {
    resolveWriteError,
    runRestore,
    startPermanentDelete,
    startEmpty,
    submitConfirm,
    retryFailedBatch,
    reconcileBatch,
  };
}
