import {
  BatchConfirmDialog,
  type BatchConfirmItem,
  BatchResultNotice,
  FolderPickerDialog,
} from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { parseDrivePortError } from "../state/reducer";
import type { BatchItemResult, DriveEntry, DrivePort, DrivePortError } from "../state/types";

export type BatchKind = "move" | "copy" | "trash" | "star" | "name";

export interface BatchPanelState {
  kind: BatchKind;
  targetFolderId: string | null;
  currentParentId: string | null;
  starred: boolean;
  results: BatchItemResult[];
  receipt: string | null;
}

export interface ConfirmState {
  mode: "move" | "copy" | "trash";
  targetId: string | null;
  items: BatchConfirmItem[];
  origin: HTMLElement | null;
}

export interface PickerState {
  mode: "move" | "copy";
  ids: string[];
  entries?: DriveEntry[];
  origin: HTMLElement | null;
}

interface BatchDialogsProps {
  sessionId: string;
  drivePort: DrivePort;
  picker: PickerState | null;
  confirm: ConfirmState | null;
  batch: BatchPanelState | null;
  canUndoTrash: boolean;
  hasUndoTrash: boolean;
  canReconcile: boolean;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onClosePicker: () => void;
  onConfirmPicker: (target: { id: string | null }) => void;
  onCloseConfirm: () => void;
  onSubmitConfirm: (remaining: readonly BatchConfirmItem[]) => void;
  onUndoTrash: () => void;
  onRetryFailedBatch: () => void;
  onReconcileBatch: () => void;
  onCloseBatch: () => void;
}

export function BatchDialogs({
  sessionId,
  drivePort,
  picker,
  confirm,
  batch,
  canUndoTrash,
  hasUndoTrash,
  canReconcile,
  onSessionChanged,
  onClosePicker,
  onConfirmPicker,
  onCloseConfirm,
  onSubmitConfirm,
  onUndoTrash,
  onRetryFailedBatch,
  onReconcileBatch,
  onCloseBatch,
}: BatchDialogsProps) {
  const confirmTitle =
    confirm?.mode === "move" ? zhCN.files.moveTo
    : confirm?.mode === "copy" ? zhCN.files.copyTo
    : zhCN.files.moveToTrash;

  return (
    <>
      {drivePort.listFolders ? (
        <FolderPickerDialog
          open={picker !== null}
          mode={picker?.mode ?? "move"}
          sourceIds={picker?.ids ?? []}
          sessionId={sessionId}
          originElement={picker?.origin ?? null}
          labels={{
            title: (picker?.mode ?? "move") === "move" ? zhCN.files.moveTo : zhCN.files.copyTo,
            rootLabel: zhCN.files.rootAncestor,
            backLabel: zhCN.files.pickerBackLabel,
            currentLocationLabel: zhCN.files.pickerCurrentLocationLabel,
            loadingLabel: zhCN.files.pickerLoadingLabel,
            emptyLabel: zhCN.files.pickerEmptyLabel,
            retryLabel: zhCN.files.pickerRetryLabel,
            reloadLabel: zhCN.files.pickerReloadLabel,
            confirmLabel:
              (picker?.mode ?? "move") === "move"
                ? zhCN.files.pickerConfirmMoveLabel
                : zhCN.files.pickerConfirmCopyLabel,
            cancelLabel: zhCN.files.cancelLabel,
          }}
          listFolders={(input) => drivePort.listFolders!(input)}
          resolveError={(error) => {
            const parsed = parseDrivePortError(error);
            if (parsed.code === "session_changed") {
              onSessionChanged(parsed, sessionId);
              return null;
            }
            return parsed.retry === "none" ? { retry: "none" } : { retry: "manual" };
          }}
          onClose={onClosePicker}
          onConfirm={onConfirmPicker}
        />
      ) : null}

      <BatchConfirmDialog
        open={confirm !== null}
        title={confirmTitle}
        cancelLabel={zhCN.files.cancelLabel}
        confirmLabel={confirmTitle}
        removeLabel={zhCN.files.removeItemLabel}
        countText={confirm?.mode === "trash" ? zhCN.files.trashConfirmCountText : zhCN.files.batchCountText}
        sizeUnknownText={zhCN.files.sizeUnknownText}
        items={confirm?.items ?? []}
        danger={confirm?.mode === "trash"}
        originElement={confirm?.origin ?? null}
        onClose={onCloseConfirm}
        onConfirm={onSubmitConfirm}
      />

      {batch ? (
        <BatchResultNotice
          results={batch.results.map((item) => ({
            entryId: item.entryId,
            name: item.name,
            outcome: item.outcome,
            code: item.code ?? null,
          }))}
          groupSucceededLabel={zhCN.files.batchSucceededLabel}
          groupFailedLabel={zhCN.files.batchFailedLabel}
          groupSkippedLabel={zhCN.shell.components.batchSkipped}
          groupUnknownLabel={zhCN.files.batchUnknownLabel}
          retryFailedLabel={zhCN.files.retryFailedLabel}
          reconcileLabel={zhCN.files.reconcileLabel}
          closeLabel={zhCN.files.closeLabel}
          action={batch.kind === "trash" && batch.results.some((item) => item.outcome === "succeeded") && hasUndoTrash && canUndoTrash ? {
            label: zhCN.files.undoTrashedAction,
            onClick: onUndoTrash,
          } : null}
          onRetryFailed={batch.kind === "name" ? undefined : onRetryFailedBatch}
          onReconcile={batch.receipt && canReconcile ? onReconcileBatch : undefined}
          onClose={onCloseBatch}
        />
      ) : null}
    </>
  );
}
