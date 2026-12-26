import {
  BatchConfirmDialog,
  type BatchConfirmItem,
  BatchResultNotice,
  FolderPickerDialog,
  SpaceNotice,
} from "../../../components";
import { batchNoticeItemsWithReasons } from "../../../domain/batchNotice";
import { driveSpaceCode, type DriveSpaceCode } from "../../../domain/driveSpace";
import { folderPickerLabels } from "../../../domain/folderPickerLabels";
import { batchResultLabels, zhCN } from "../../../locales/zh-CN";
import { parseDrivePortError } from "../state/reducer";
import type { BatchItemResult, DriveEntry, DrivePort, DrivePortError } from "../state/types";

export type BatchKind = "move" | "copy" | "trash" | "star" | "name" | "pack" | "unpack";

/** Kinds whose failed items have no 仅重试失败项: the name needs a change, or the reason stays the same. */
const NO_RETRY: readonly BatchKind[] = ["name", "pack", "unpack"];

export interface BatchPanelState {
  key: number;
  kind: BatchKind;
  targetFolderId: string | null;
  currentParentId: string | null;
  starred: boolean;
  results: BatchItemResult[];
  receipt: string | null;
  /** LC-77: the optimistic operation a name dialog owns. */
  pendingOperationId?: string | null;
}

export interface ConfirmState {
  mode: "move" | "copy" | "trash";
  targetId: string | null;
  items: BatchConfirmItem[];
  origin: HTMLElement | null;
}

export interface SpaceRefusal {
  code: DriveSpaceCode;
  kind?: BatchKind;
  count: number;
}

export interface PickerState {
  mode: "move" | "copy";
  ids: string[];
  entries?: DriveEntry[];
  origin: HTMLElement | null;
  /** FB-23: sources' current parent folder (blocked as a target). */
  sourceParentId: string | null;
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
  reconciling: boolean;
  onCloseBatchStart: () => void;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onClosePicker: () => void;
  onConfirmPicker: (target: { id: string | null }) => void;
  onCloseConfirm: () => void;
  onSubmitConfirm: (remaining: readonly BatchConfirmItem[]) => void;
  onUndoTrash: () => void;
  onRetryFailedBatch: () => void;
  onReconcileBatch: () => void;
  onCloseBatch: () => void;
  /** SPC-B04: the whole request was refused by the quota. */
  spaceRefusal?: SpaceRefusal | null;
  onCloseSpaceRefusal?: () => void;
}

function spaceRefusalUndone(refusal: SpaceRefusal): string | undefined {
  if (refusal.kind === "copy") return zhCN.driveSpace.undone.copied(refusal.count);
  if (refusal.kind === "pack") return zhCN.driveSpace.undone.packed;
  if (refusal.kind === "unpack") return zhCN.driveSpace.undone.unpacked;
  return undefined;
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
  reconciling,
  onCloseBatchStart,
  onSessionChanged,
  onClosePicker,
  onConfirmPicker,
  onCloseConfirm,
  onSubmitConfirm,
  onUndoTrash,
  onRetryFailedBatch,
  onReconcileBatch,
  onCloseBatch,
  spaceRefusal,
  onCloseSpaceRefusal,
}: BatchDialogsProps) {
  const confirmTitle =
    confirm?.mode === "move" ? zhCN.files.moveTo
    : confirm?.mode === "copy" ? zhCN.files.copyTo
    : zhCN.files.moveToTrash;
  const pickerMode = picker?.mode ?? "move";
  const batchSpaceCode = batch
    ? batch.results.map((item) => driveSpaceCode(item.code)).find((code) => code !== null) ?? null
    : null;

  return (
    <>
      {drivePort.listFolders ? (
        <FolderPickerDialog
          open={picker !== null}
          mode={pickerMode}
          sourceIds={picker?.ids ?? []}
          sourceParentId={picker?.sourceParentId}
          sessionId={sessionId}
          originElement={picker?.origin ?? null}
          labels={folderPickerLabels(zhCN.files, {
            title: pickerMode === "move" ? zhCN.files.moveTo : zhCN.files.copyTo,
            confirmLabel:
              pickerMode === "move"
                ? zhCN.files.pickerConfirmMoveLabel
                : zhCN.files.pickerConfirmCopyLabel,
          })}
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
        spaceLabels={confirm?.mode === "copy" ? zhCN.driveSpace : undefined}
        onClose={onCloseConfirm}
        onConfirm={onSubmitConfirm}
      />

      {spaceRefusal ? (
        <SpaceNotice code={spaceRefusal.code} labels={zhCN.driveSpace} fullWidth
          undone={spaceRefusalUndone(spaceRefusal)}
          onDismiss={onCloseSpaceRefusal} dismissLabel={zhCN.common.close} />
      ) : null}
      {batch && batchSpaceCode ? (
        <SpaceNotice
          key={`space-${batch.key}`}
          code={batchSpaceCode}
          labels={zhCN.driveSpace}
          fullWidth
          undone={batch.kind === "copy"
            ? zhCN.driveSpace.undone.copied(batch.results.filter((item) => item.outcome !== "succeeded").length)
            : batch.kind === "pack" ? zhCN.driveSpace.undone.packed
            : batch.kind === "unpack" ? zhCN.driveSpace.undone.unpacked
            : undefined}
        />
      ) : null}
      {batch ? (
        <BatchResultNotice
          key={batch.key}
          results={batchNoticeItemsWithReasons(batch.results, zhCN.files.batchFailureReasons)}
          {...batchResultLabels}
          action={batch.kind === "trash" && batch.results.some((item) => item.outcome === "succeeded") && hasUndoTrash && canUndoTrash ? {
            label: zhCN.files.undoTrashedAction,
            onClick: onUndoTrash,
          } : null}
          onRetryFailed={NO_RETRY.includes(batch.kind) ? undefined : onRetryFailedBatch}
          onReconcile={batch.receipt && canReconcile ? onReconcileBatch : undefined}
          reconciling={reconciling}
          onCloseStart={onCloseBatchStart}
          onClose={onCloseBatch}
        />
      ) : null}
    </>
  );
}
