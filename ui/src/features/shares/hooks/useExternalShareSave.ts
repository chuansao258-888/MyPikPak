import { useCallback, useRef, useState } from "react";
import { newRequestId } from "../../../domain/id";
import type { CloudTarget } from "../../../domain/cloud";
import { shares as copy } from "../../../locales/zh-CN/shares";
import type { BatchItemResult, DrivePort, DrivePortError } from "../../files";
import { shareError } from "../components/ShareFeedback";
import { useSavedNotice } from "./useSavedNotice";
import type { SessionChanged, SharedFile, SharePort } from "../state/types";

export interface ExternalShareBatch {
  key: number;
  target: string | null;
  targetName: string;
  results: BatchItemResult[];
  receipt: string | null;
  landed?: { id: string | null; name: string } | null;
}

export interface ExternalShareSaveState {
  status: "running" | "attention";
  target: CloudTarget;
  results: BatchItemResult[];
  receipt: string | null;
  landedFolder: { id: string | null; name: string } | null;
  moveFailed: boolean;
  createdIds: string[];
  pendingMoves?: { ids: string[]; target: CloudTarget }[];
  errorMessage: string | null;
}

interface UseExternalShareSaveOptions {
  shareCode: string;
  sessionId: string;
  port: SharePort;
  moveEntries?: DrivePort["moveEntries"];
  onOpenFolder?: (folderId: string | null, name: string) => void;
  onContentRevision: () => void;
  onSessionChanged?: SessionChanged;
  onPublishFeedback?: (message: string, action: { label: string; onClick: () => void }) => void;
  /** LC-124 R5: delegate saving to app-level `useRunningSaves`. */
  onSaveToOwner?: (input: {
    shareCode: string;
    passcode: string | null;
    itemIds: string[];
    itemNames?: string[];
    target: CloudTarget;
    previous?: BatchItemResult[];
  }) => void;
  ownerState?: ExternalShareSaveState | null;
  onRetryOwnerMove?: () => void;
  onReconcileOwner?: () => void;
  onDismissOwner?: () => void;
}

const SHARE_SAVE_MAX = 2_000;

/**
 * LC-124 R5: keeps share-page saving outside the long `ExternalSharePage` file.
 * When `onSaveToOwner` is provided (in the app shell), saving immediately clears
 * selection, locks nothing, and delegates execution/retry/reconcile to `useRunningSaves`.
 */
// reuse-ignore: state of the save of one share page; BatchResultNotice only draws its rows.
export function useExternalShareSave({
  shareCode,
  sessionId,
  port,
  moveEntries,
  onOpenFolder,
  onContentRevision,
  onSessionChanged,
  onPublishFeedback,
  onSaveToOwner,
  ownerState,
  onRetryOwnerMove,
  onReconcileOwner,
  onDismissOwner,
}: UseExternalShareSaveOptions) {
  const [localBatch, setLocalBatch] = useState<ExternalShareBatch | null>(null);
  const [localPending, setLocalPending] = useState(false);
  const [localError, setLocalError] = useState<DrivePortError | null>(null);
  const runningRef = useRef(false);
  const batchKeyRef = useRef(0);
  const scopeRef = useRef(0);

  const notice = useSavedNotice({
    sessionId,
    onOpenFolder,
    publish: onPublishFeedback,
    moveEntries,
    onContentRevision,
  });

  const resetLocal = useCallback(() => {
    scopeRef.current += 1;
    runningRef.current = false;
    setLocalBatch(null);
    setLocalPending(false);
    setLocalError(null);
  }, []);

  const save = useCallback(async (input: {
    itemIds: string[];
    itemNames?: string[];
    items: SharedFile[];
    passcode: string | null;
    targetId: string | null;
    targetName: string;
    previous?: BatchItemResult[];
    onSucceededIds?: (ids: string[]) => void;
    onClearSelection?: () => void;
    onTooMany?: () => void;
  }) => {
    if (!port.save || !input.itemIds.length) return;
    if (input.itemIds.length > SHARE_SAVE_MAX) {
      input.onTooMany?.();
      return;
    }
    const itemNames = input.itemNames && input.itemNames.length === input.itemIds.length
      ? input.itemNames
      : (() => {
          const byId = new Map(input.items.map((item) => [item.id, item.name]));
          const names = input.itemIds.map((id) => byId.get(id) ?? "");
          return names.every((name) => name.length > 0) ? names : undefined;
        })();

    if (onSaveToOwner) {
      input.onClearSelection?.();
      onSaveToOwner({
        shareCode,
        passcode: input.passcode,
        itemIds: input.itemIds,
        itemNames,
        target: { id: input.targetId, name: input.targetName },
        previous: input.previous,
      });
      return;
    }

    const previous = input.previous ?? [];
    if (runningRef.current || localBatch?.receipt) return;
    const expected = scopeRef.current;
    runningRef.current = true;
    setLocalPending(true);
    setLocalError(null);
    try {
      const result = await port.save({
        expectedSessionId: sessionId,
        requestId: newRequestId(),
        shareCode,
        passcode: input.passcode,
        itemIds: input.itemIds,
        itemNames,
        targetFolderId: input.targetId,
      });
      if (scopeRef.current !== expected) return;
      const results = [...previous.filter((item) => !input.itemIds.includes(item.entryId)), ...result.results];
      const succeededIds = result.results
        .filter((item) => item.outcome === "succeeded")
        .map((item) => item.entryId);
      if (succeededIds.length > 0) input.onSucceededIds?.(succeededIds);
      const receipt = results.find((item) => item.outcome === "unknown" && item.operationId)?.operationId ?? null;
      setLocalBatch(
        results.some((item) => item.outcome !== "succeeded")
          ? { key: ++batchKeyRef.current, target: input.targetId, targetName: input.targetName, results, receipt, landed: result.landedFolder }
          : null,
      );
      if (result.savedCount > 0) onContentRevision();
      if (results.every((item) => item.outcome === "succeeded")) {
        if (result.moveFailed) {
          notice.setFailed({
            landing: result.landedFolder,
            target: { id: input.targetId, name: input.targetName },
            ids: result.createdIds,
          });
        } else {
          notice.show(result.landedFolder);
        }
        input.onClearSelection?.();
      }
    } catch (failure) {
      if (scopeRef.current !== expected) return;
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (parsed.retry === "reconcile" && parsed.operationId) {
        const results: BatchItemResult[] = [
          ...previous.filter((item) => !input.itemIds.includes(item.entryId)),
          ...input.items.filter((item) => input.itemIds.includes(item.id)).map((item) => ({
            entryId: item.id,
            name: item.name,
            outcome: "unknown" as const,
            operationId: parsed.operationId,
          })),
        ];
        setLocalBatch({
          key: ++batchKeyRef.current,
          target: input.targetId,
          targetName: input.targetName,
          results,
          receipt: parsed.operationId,
        });
      } else {
        setLocalError(parsed);
      }
    } finally {
      if (scopeRef.current === expected) {
        runningRef.current = false;
        setLocalPending(false);
      }
    }
  }, [localBatch?.receipt, notice, onContentRevision, onSaveToOwner, onSessionChanged, port, sessionId, shareCode]);

  const reconcile = useCallback(async (onSucceededIds?: (ids: string[]) => void, onClearSelection?: () => void) => {
    if (onReconcileOwner && ownerState?.receipt) {
      onReconcileOwner();
      return;
    }
    if (!localBatch?.receipt || runningRef.current) return;
    const expected = scopeRef.current;
    runningRef.current = true;
    setLocalPending(true);
    setLocalError(null);
    try {
      const outcome = await port.reconcile({ expectedSessionId: sessionId, mutationReceiptId: localBatch.receipt });
      if (scopeRef.current !== expected) return;
      const observed = new Map(outcome.results.map((item) => [item.entryId, item]));
      const results = localBatch.results.map((item) => observed.get(item.entryId) ?? item);
      const reconciled = results.filter((item) => item.outcome === "succeeded").map((item) => item.entryId);
      if (reconciled.length > 0) onSucceededIds?.(reconciled);
      const unresolved = results.some((item) => item.outcome === "unknown");
      const hasFailures = results.some((item) => item.outcome === "failed");
      setLocalBatch(
        unresolved || hasFailures
          ? { ...localBatch, results, receipt: unresolved ? localBatch.receipt : null }
          : null,
      );
      if (outcome.results.some((item) => item.outcome === "succeeded")) onContentRevision();
      if (!unresolved && !hasFailures) {
        notice.showReconciled(localBatch.landed ?? null);
        onClearSelection?.();
      }
    } catch (failure) {
      if (scopeRef.current === expected) setLocalError(shareError(failure, sessionId, onSessionChanged));
    } finally {
      if (scopeRef.current === expected) {
        runningRef.current = false;
        setLocalPending(false);
      }
    }
  }, [localBatch, notice, onContentRevision, onReconcileOwner, onSessionChanged, ownerState?.receipt, port, sessionId]);

  const activeBatch: ExternalShareBatch | null = ownerState && ownerState.results.some((item) => item.outcome !== "succeeded")
    ? {
        key: 0,
        target: ownerState.target.id,
        targetName: ownerState.target.name,
        results: ownerState.results,
        receipt: ownerState.receipt,
        landed: ownerState.landedFolder,
      }
    : localBatch;

  const moveFailed = ownerState?.moveFailed
    ? {
        landing: ownerState.landedFolder,
        target: ownerState.pendingMoves?.length === 1 ? ownerState.pendingMoves[0]!.target : ownerState.target,
        ids: ownerState.createdIds,
        warning: (() => {
          const landing = ownerState.landedFolder?.name ?? copy.external.savedFeedback;
          const moveCount = ownerState.pendingMoves?.length ?? 0;
          const base = moveCount > 1
            ? copy.external.moveFailedMany(landing, moveCount)
            : copy.external.moveFailed(
                landing,
                moveCount === 1 ? ownerState.pendingMoves![0]!.target.name : ownerState.target.name,
              );
          return ownerState.errorMessage ? `${base}（${ownerState.errorMessage}）` : base;
        })(),
        retry: () => onRetryOwnerMove?.(),
      }
    : notice.failed
      ? {
          landing: notice.failed.landing,
          target: notice.failed.target,
          ids: notice.failed.ids,
          warning: notice.warning!,
          retry: () => { void notice.retry(); },
        }
      : null;

  const dismissBatch = useCallback(() => {
    if (ownerState && onDismissOwner) onDismissOwner();
    else setLocalBatch(null);
  }, [onDismissOwner, ownerState]);

  return {
    batch: activeBatch,
    moveFailed,
    pending: localPending,
    noticePending: notice.pending,
    error: localError,
    resetLocal,
    save,
    reconcile,
    dismissBatch,
  };
}
