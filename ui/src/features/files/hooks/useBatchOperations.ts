import { useCallback, useRef, useState, type MutableRefObject } from "react";
import type { BatchConfirmItem } from "../../../components";
import type { TarPackResult, TarTaskSnapshot, TarUnpackInput } from "../../../domain/cloud";
import { newRequestId } from "../../../domain/id";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { BatchKind, BatchPanelState, ConfirmState, PickerState, SpaceRefusal } from "../dialogs/BatchDialogs";
import { beginOptimisticFilesOperation, beginRetryInitial, parseDrivePortError, recordTrashedEntries, rollbackOptimisticFilesOperation, settleOptimisticFilesOperation } from "../state/reducer";
import { applyBatchStateChange, runningTarActions } from "../state/selectors";
import { buildRestoreRecord, mergeRestoreRecord, type RestorableEntry } from "../state/restoreRecords";
import { reconcileTarResults, tarRunResults, unpackedPatch } from "../state/tarResults";
import { markPendingUnknown } from "../../../domain/pendingOverlay";
import { driveSpaceCode } from "../../../domain/driveSpace";
import type { BatchItemResult, DriveEntry, DrivePort, DrivePortError, FilesState } from "../state/types";

export type TrashUndoResult = { status: "restored"; count: number } | { status: "failed" | "stale" };

interface UseBatchOperationsOptions {
  sessionId: string;
  drivePort: DrivePort;
  stateRef: MutableRefObject<FilesState>;
  mountedRef: MutableRefObject<boolean>;
  onSessionChangedRef: MutableRefObject<(error: DrivePortError, expectedSessionId: string) => void>;
  updateFiles: (updater: (prev: FilesState) => FilesState) => void;
  selectedEntries: DriveEntry[];
  allSelectedStarred: boolean;
  moveToTrash?: (input: { entryIds: string[]; expectedSessionId: string; requestId: string }) => Promise<BatchItemResult[]>;
  reconcileTrashMutation?: DrivePort["reconcileMutation"];
  unpackTar?: (input: TarUnpackInput) => Promise<TarPackResult>;
  getTarStatus?: (input: { operationId: string; expectedSessionId: string }) => Promise<TarTaskSnapshot>;
  onTrashSucceeded?: (entryIds: string[], options: { toast: boolean }) => void;
  onUndoTrash?: () => Promise<TrashUndoResult>;
  announce: (text: string) => void;
  showToast: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
  showError?: (message: string) => void;
  navigateToFolder: (targetId: string | null) => void;
}

export type FinishBatch = ReturnType<typeof useBatchOperations>["finishBatch"];


export function useBatchOperations({
  sessionId, drivePort, stateRef, mountedRef, onSessionChangedRef, updateFiles,
  selectedEntries, allSelectedStarred, moveToTrash, reconcileTrashMutation, unpackTar, getTarStatus,
  onTrashSucceeded, onUndoTrash, announce, showToast, showError, navigateToFolder,
}: UseBatchOperationsOptions) {
  const [picker, setPicker] = useState<PickerState | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState | null>(null);
  const [batch, setShownBatch] = useState<BatchPanelState | null>(null);
  const batchRef = useRef<BatchPanelState | null>(null);
  const batchKey = useRef(0);
  const [checkingBatch, setCheckingBatch] = useState<BatchPanelState | null>(null);
  /** SPC-B04: a whole request refused by the quota keeps its sentence on the page. */
  const [spaceRefusal, setSpaceRefusal] = useState<SpaceRefusal | null>(null);
  const checkingRef = useRef<BatchPanelState | null>(null);
  const setBatch = useCallback((value: BatchPanelState | null | ((shown: BatchPanelState | null) => BatchPanelState | null)) => {
    // Promise handlers must see replacements even before React commits the new card.
    batchRef.current = typeof value === "function" ? value(batchRef.current) : value;
    setShownBatch(batchRef.current);
  }, []);
  /** The last pack or unpack without a failure. A pack ends late, so it must not take the place of another batch's notice. */
  const [finishedTar, setFinishedTar] = useState<BatchPanelState | null>(null);
  // CONS-R7: while one batch of a kind is in flight, a repeat click is ignored so the same-frame
  // double-click issues exactly one IPC (UX-01). Cleared when the batch settles or fails.
  const inFlight = useRef<Set<string>>(new Set());

  const finishBatch = useCallback(
    (kind: BatchKind, results: BatchItemResult[], targetFolderId: string | null, currentParentId: string | null, starred: boolean, receipt: string | null, pendingOperationId: string | null = null) => {
      if (!mountedRef.current) return;
      const unknown = results.filter((item) => item.outcome === "unknown");
      const succeededIds = results.filter((item) => item.outcome === "succeeded").map((item) => item.entryId);
      const succeededCount = succeededIds.length;
      const current = stateRef.current;
      if (mountedRef.current && current.parentId === currentParentId && current.sessionId === sessionId) {
        updateFiles((prev) => {
          let next = prev;
          if (kind === "name" && pendingOperationId && results.length === 1) {
            if (results[0]!.outcome === "succeeded") {
              next = settleOptimisticFilesOperation(next, [pendingOperationId]);
            } else if (results[0]!.outcome === "failed" || results[0]!.outcome === "skipped") {
              next = rollbackOptimisticFilesOperation(next, [pendingOperationId]);
            }
          }
          // BRW-B18-R5: a trash settle arriving after a restore must not remove the rows that
          // the completed restore already claimed (they were re-inserted by the restore signal).
          const claimed = kind === "trash" ? next.restorableTrash?.restoredIds ?? [] : [];
          const effective = claimed.length > 0 ? results.filter((item) => !claimed.includes(item.entryId)) : results;
          return applyBatchStateChange(next, kind, effective, targetFolderId, starred);
        });
      }
      // Each result gets its own card so it cannot inherit an old exit.
      const panel = { key: ++batchKey.current, kind, targetFolderId, currentParentId, starred, results, receipt, pendingOperationId };
      if (succeededCount === results.length) {
        setBatch((shown) => kind === "pack" && shown?.kind !== "pack" ? shown : null);
        if (kind === "pack" || kind === "unpack") setFinishedTar(panel);
        if (kind === "move" || kind === "copy") {
          showToast(kind === "move" ? zhCN.files.movedToast(succeededCount) : zhCN.files.copiedToast(succeededCount),
            "check", { label: zhCN.files.viewAction, onClick: () => navigateToFolder(targetFolderId) });
        }
      } else {
        if (kind === "trash" && succeededIds.length > 0) onTrashSucceeded?.(succeededIds, { toast: false });
        setBatch({ ...panel, receipt: receipt ?? unknown.find((item) => item.operationId)?.operationId ?? null });
      }
    },
    [announce, mountedRef, navigateToFolder, onTrashSucceeded, sessionId, setBatch, showToast, stateRef, updateFiles],
  );

  const handleWriteError = useCallback((error: unknown, context?: { kind?: BatchKind; count?: number }) => {
    const parsed = parseDrivePortError(error);
    if (parsed.code === "session_changed") {
      onSessionChangedRef.current(parsed, sessionId);
      return;
    }
    const space = driveSpaceCode(parsed);
    setSpaceRefusal(space ? { code: space, kind: context?.kind, count: context?.count ?? 0 } : null);
    if (space) return;
    const reportError = showError ?? showToast;
    reportError(resolveMessage(parsed.messageKey));
  }, [onSessionChangedRef, sessionId, showError, showToast]);

  const runBatch = useCallback(
    (kind: BatchKind, entryIds: string[], targetFolderId: string | null, starred: boolean, previous?: BatchPanelState, known: readonly DriveEntry[] = []) => {
      // CONS-R7: ignore a repeat of the same batch while one is in flight (same-frame double click → one IPC).
      // Keyed by kind + target + starred: another file's batch, or unstar right after star, still runs.
      const flightKey = `${kind}:${starred}:${targetFolderId ?? ""}:${[...entryIds].sort().join(",")}`;
      if (entryIds.length === 0 || inFlight.current.has(flightKey)) return;
      inFlight.current.add(flightKey);
      setSpaceRefusal(null);
      const { parentId: currentParentId, facet: currentFacet } = stateRef.current;
      const input = { entryIds, expectedSessionId: sessionId, requestId: newRequestId() };
      const entries = new Map(stateRef.current.items.map((item) => [item.id, item]));
      const indexes = new Map(stateRef.current.items.map((item, index) => [item.id, index]));
      const nameOf = (entryId: string) => (entries.get(entryId) ?? known.find((entry) => entry.id === entryId))?.name ?? entryId;
      const operationIds = new Map(entryIds.map((entryId) => [entryId, `${input.requestId}:${entryId}`]));
      // BRW-B18b/R4: only a trash batch owns the restore record. A fresh batch (the single undo
      // target) replaces it with its rows at their pre-remove index; a retry of failed items
      // merges into the existing same-scope record; other kinds leave the record untouched.
      const restoreEntries: RestorableEntry[] = kind === "trash"
        ? entryIds
            .map((entryId) => {
              const entry = entries.get(entryId);
              return entry ? { entry, snapshotIndex: indexes.get(entryId) ?? 0 } : null;
            })
            .filter((item): item is RestorableEntry => item !== null)
        : [];
      const restoreScope = { sessionId, parentId: stateRef.current.parentId, facet: stateRef.current.facet };
      updateFiles((prev) => recordTrashedEntries(
        entryIds.reduce((next, entryId) => {
          const entry = entries.get(entryId);
          if (!entry) return next;
          const id = operationIds.get(entryId)!;
          const snapshotIndex = indexes.get(entryId);
          // BRW-B16: the optimistic remove applies to the starred facet LIST only; a folder
          // opened inside the facet keeps the row (patch), like any other folder.
          if (kind === "star" && next.facet === "starred" && next.parentId === null && !starred) return beginOptimisticFilesOperation(next, id, { id, kind: "remove", entry, snapshotIndex });
          if (kind === "star") return beginOptimisticFilesOperation(next, id, { id, kind: "patch", entry, patch: { starred }, snapshotIndex });
          if (kind === "unpack") return beginOptimisticFilesOperation(next, id, { id, kind: "patch", entry, patch: unpackedPatch(entry), snapshotIndex, action: "unpack" });
          if (kind === "move" && targetFolderId === currentParentId) return next;
          if (kind === "copy") return next;
          return beginOptimisticFilesOperation(next, id, { id, kind: "remove", entry, snapshotIndex });
        }, prev),
        kind !== "trash"
          ? prev.restorableTrash
          : previous
            ? mergeRestoreRecord(prev.restorableTrash, restoreScope, restoreEntries)
            : buildRestoreRecord(restoreScope, restoreEntries),
      ));
      if (kind === "trash") onTrashSucceeded?.(entryIds, { toast: true });
      if (kind === "star") announce(zhCN.files.starredAnnouncement(starred, entryIds.length));
      const settle = (results: BatchItemResult[]) => {
        inFlight.current.delete(flightKey);
        const succeeded = results.filter((item) => item.outcome === "succeeded").map((item) => operationIds.get(item.entryId)!).filter(Boolean);
        const failed = results.filter((item) => item.outcome === "failed" || item.outcome === "skipped").map((item) => operationIds.get(item.entryId)!).filter(Boolean);
        updateFiles((prev) => {
          const settled = rollbackOptimisticFilesOperation(settleOptimisticFilesOperation(prev, succeeded), failed);
          const unknown = results.filter((item) => item.outcome === "unknown")
            .map((item) => operationIds.get(item.entryId)!).filter(Boolean);
          if (unknown.length === 0) return settled;
          if (kind === "unpack") {
            // The folder name is a guess until an authoritative listing comes back.
            const restored = rollbackOptimisticFilesOperation(settled, unknown);
            return restored.sessionId === sessionId && restored.parentId === currentParentId && restored.facet === currentFacet
              ? beginRetryInitial(restored) : restored;
          }
          return { ...settled, pendingOverlay: markPendingUnknown(settled.pendingOverlay, unknown) };
        });
        const retained = previous?.results.filter((item) => !entryIds.includes(item.entryId)) ?? [];
        finishBatch(kind, [...retained, ...results], targetFolderId, currentParentId, starred, null);
      };
      const fail = (error: unknown) => {
        inFlight.current.delete(flightKey);
        const parsed = parseDrivePortError(error);
        if (parsed.retry !== "reconcile" || !parsed.operationId) {
          updateFiles((prev) => rollbackOptimisticFilesOperation(prev, [...operationIds.values()]));
          handleWriteError(error, { kind, count: entryIds.length });
          return;
        }
        settle(entryIds.map((entryId) => ({
          entryId, name: nameOf(entryId), outcome: "unknown", operationId: parsed.operationId,
        })));
      };
      if (kind === "move" && drivePort.moveEntries) {
        void drivePort.moveEntries({ ...input, targetFolderId }).then((outcome) => settle(outcome.results), fail);
        return;
      }
      if (kind === "copy" && drivePort.copyEntries) {
        void drivePort.copyEntries({ ...input, targetFolderId }).then((outcome) => settle(outcome.results), fail);
        return;
      }
      if (kind === "star" && drivePort.setStarred) {
        void drivePort.setStarred({ ...input, starred }).then(settle, fail);
        return;
      }
      if (kind === "trash" && moveToTrash) {
        void moveToTrash(input).then(settle, fail);
        return;
      }
      if (kind === "unpack" && unpackTar) {
        const tarEntries = entryIds.map((id) => ({ id, name: nameOf(id) }));
        void unpackTar({ ...input, originFolderId: targetFolderId }).then((run) => {
          settle(tarRunResults(tarEntries, run) ?? tarEntries.map(({ id, name }) => ({
            entryId: id, name, outcome: "unknown", operationId: run.operationId,
          })));
        }, fail);
        return;
      }
      // No dispatch path matched (capability missing) — release the in-flight guard.
      inFlight.current.delete(flightKey);
    },
    [drivePort, finishBatch, handleWriteError, moveToTrash, sessionId, stateRef, unpackTar, updateFiles],
  );

  const retryFailedBatch = useCallback(() => {
    if (!batch || batch.kind === "name") return;
    const failed = batch.results.filter((item) => item.outcome === "failed");
    if (failed.length === 0) return;
    runBatch(batch.kind, failed.map((item) => item.entryId), batch.targetFolderId, batch.starred, batch);
  }, [batch, runBatch]);

  const reconcileTar: DrivePort["reconcileMutation"] = getTarStatus && batch
    ? (input) => getTarStatus({ operationId: input.mutationReceiptId, expectedSessionId: input.expectedSessionId })
      .then((task) => ({ status: "resolved", results: reconcileTarResults(batch.results, task) }))
    : undefined;
  const reconcile = batch?.kind === "trash" ? reconcileTrashMutation
    : batch?.kind === "pack" || batch?.kind === "unpack" ? reconcileTar : drivePort.reconcileMutation;
  const cancelReconcile = useCallback(() => {
    checkingRef.current = null;
    setCheckingBatch(null);
  }, []);
  const closeBatch = useCallback(() => {
    const current = batch;
    if (!current || batchRef.current !== current) return;
    setBatch((shown) => shown === current ? null : shown);
    if (current.kind !== "name" || !current.pendingOperationId
      || !current.results.some((item) => item.outcome === "unknown")) return;
    const state = stateRef.current;
    if (!mountedRef.current || state.sessionId !== sessionId || state.parentId !== current.currentParentId) return;
    const pendingOperationId = current.pendingOperationId;
    updateFiles((prev) => beginRetryInitial(rollbackOptimisticFilesOperation(prev, [pendingOperationId])));
  }, [batch, mountedRef, sessionId, setBatch, stateRef, updateFiles]);
  const reconcileBatch = useCallback(() => {
    if (!batch?.receipt || !reconcile || batchRef.current !== batch || checkingRef.current === batch) return;
    const receipt = batch.receipt;
    checkingRef.current = batch;
    setCheckingBatch(batch);
    const acceptAnswer = () => {
      if (checkingRef.current !== batch) return false;
      cancelReconcile();
      return mountedRef.current && stateRef.current.sessionId === sessionId && batchRef.current === batch;
    };
    void reconcile({ mutationReceiptId: receipt, expectedSessionId: sessionId }).then(
      (outcome) => {
        if (!acceptAnswer()) return;
        const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
        const results = batch.kind === "name" && outcome.results.length
          ? outcome.results
          : batch.results.map((item) => item.operationId === receipt ? observed.get(item.entryId) ?? item : item);
        finishBatch(batch.kind, results, batch.targetFolderId, batch.currentParentId, batch.starred, null, batch.pendingOperationId);
        if (batch.kind === "unpack") {
          updateFiles((prev) => prev.parentId === batch.currentParentId ? beginRetryInitial(prev) : prev);
        }
      },
      (error: unknown) => {
        if (!acceptAnswer()) return;
        if (parseDrivePortError(error).code === "operation_not_found") {
          updateFiles((prev) => beginRetryInitial(prev));
          setBatch(null);
        }
        handleWriteError(error, { kind: batch.kind, count: batch.results.filter((item) => item.outcome !== "succeeded").length });
      },
    );
  }, [batch, cancelReconcile, reconcile, finishBatch, handleWriteError, mountedRef, sessionId, setBatch, stateRef, updateFiles]);

  const openTrashConfirm = useCallback(() => {
    if (!moveToTrash) return;
    const ids = stateRef.current.selectedIds;
    if (ids.length === 0) return;
    const items = stateRef.current.items.filter((item) => ids.includes(item.id));
    if (items.length === 0) return;
    // OQ-03 (user 2026-11-24): moving to trash is undoable, so it runs at once; the T2 capsule offers 撤销.
    runBatch("trash", items.map((item) => item.id), null, false);
  }, [moveToTrash, runBatch, stateRef]);

  const openPicker = useCallback((mode: "move" | "copy", origin: HTMLElement | null = null) => {
    const ids = stateRef.current.selectedIds;
    if (ids.length > 0) setPicker({ mode, ids, origin, sourceParentId: stateRef.current.parentId });
  }, [stateRef]);

  const openPickerForEntries = useCallback((mode: "move" | "copy", entries: DriveEntry[], origin: HTMLElement | null = null) => {
    if (entries.length > 0) {
      setPicker({ mode, ids: entries.map((e) => e.id), entries, origin, sourceParentId: stateRef.current.parentId });
    }
  }, [stateRef]);

  const openTrashConfirmForEntries = useCallback((entries: DriveEntry[], _origin: HTMLElement | null = null) => {
    if (!moveToTrash || entries.length === 0) return;
    // CONS-R6 (CON-A-1): 移到回收站 is undoable (OQ-03), so the context menu / host action use the
    // SAME contract as the bottom bar and Delete — run at once, the T2 capsule offers 撤销. No confirm dialog.
    runBatch("trash", entries.map((item) => item.id), null, false);
  }, [moveToTrash, runBatch]);

  const confirmPicker = useCallback((target: { id: string | null }) => {
    const current = picker;
    if (!current) return;
    const sourcePool = current.entries ?? stateRef.current.items;
    const items = sourcePool
      .filter((item) => current.ids.includes(item.id))
      .map((item) => ({ id: item.id, name: item.name, sizeBytes: item.kind === "folder" ? null : item.sizeBytes }));
    setPicker(null);
    setConfirm({ mode: current.mode, targetId: target.id, items, origin: current.origin });
  }, [picker, stateRef]);

  const submitConfirm = useCallback((remaining: readonly BatchConfirmItem[]) => {
    const current = confirm;
    if (!current || remaining.length === 0) return;
    setConfirm(null);
    runBatch(current.mode, remaining.map((item) => item.id), current.targetId, false);
  }, [confirm, runBatch]);

  const unpackEntries = useCallback((entries: readonly DriveEntry[]) => {
    const { items, parentId, pendingOverlay } = stateRef.current;
    const running = runningTarActions(pendingOverlay);
    if (entries.some((entry) => running.has(entry.id))) return;
    // The viewer card can name a file of another folder; without an origin the host finds it by its id.
    const listed = entries.every((entry) => items.some((item) => item.id === entry.id));
    runBatch("unpack", entries.map((entry) => entry.id), listed ? parentId : null, false, undefined, entries);
  }, [runBatch, stateRef]);

  const runStarForEntries = useCallback((entries: DriveEntry[]) => {
    if (!drivePort.setStarred || entries.length === 0) return;
    const allStarred = entries.every((item) => item.starred);
    runBatch("star", entries.map((item) => item.id), null, !allStarred);
  }, [drivePort, runBatch]);

  const handleUndoBatchTrash = useCallback(() => {
    if (!onUndoTrash) return;
    // Keep failed/unknown rows and their retry/reconcile actions.
    void onUndoTrash().then((outcome) => {
      if (outcome.status === "restored" || outcome.status === "stale") {
        // A new T2 may have atomically consumed App's target while this persistent T3 stayed mounted.
        // Keep unresolved rows, but never leave a stale restore action behind.
        setBatch((current) => current ? {
          ...current,
          results: current.results.filter((item) => item.outcome !== "succeeded"),
        } : current);
      }
    });
  }, [onUndoTrash, setBatch]);

  const runStar = useCallback(() => {
    if (!drivePort.setStarred || selectedEntries.length === 0) return;
    runBatch("star", selectedEntries.map((item) => item.id), null, !allSelectedStarred);
  }, [allSelectedStarred, drivePort, runBatch, selectedEntries]);

  return {
    picker, setPicker, confirm, setConfirm, batch, closeBatch, finishedTar, setFinishedTar,
    spaceRefusal, clearSpaceRefusal: () => setSpaceRefusal(null),
    canReconcile: Boolean(reconcile), reconciling: batch !== null && checkingBatch === batch, cancelReconcile,
    finishBatch, handleWriteError, retryFailedBatch, reconcileBatch,
    openTrashConfirm, openTrashConfirmForEntries, openPicker, openPickerForEntries,
    confirmPicker, submitConfirm, runStar, runStarForEntries, unpackEntries, handleUndoBatchTrash,
  };
}
