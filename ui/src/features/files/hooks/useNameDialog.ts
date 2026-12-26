import { useCallback, useRef, useState, type MutableRefObject } from "react";
import { newRequestId } from "../../../domain/id";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { NamesTakenLookup } from "../../../domain/namesTaken";
import type { BatchKind } from "../dialogs/BatchDialogs";
import { beginOptimisticFilesOperation, parseDrivePortError, rollbackOptimisticFilesOperation, settleCreatedFilesEntry, settleOptimisticFilesOperation } from "../state/reducer";
import type { BatchItemResult, DriveEntry, DrivePort, FilesState } from "../state/types";
import { useNameCheck } from "./useNameCheck";

interface UseNameDialogOptions {
  sessionId: string;
  drivePort: DrivePort;
  stateRef: MutableRefObject<FilesState>;
  mountedRef: MutableRefObject<boolean>;
  updateFiles: (updater: (prev: FilesState) => FilesState) => void;
  announce: (text: string) => void;
  finishBatch: (
    kind: BatchKind,
    results: BatchItemResult[],
    targetFolderId: string | null,
    currentParentId: string | null,
    starred: boolean,
    receipt: string | null,
    pendingOperationId?: string | null,
  ) => void;
  handleWriteError: (error: unknown) => void;
  namesTaken?: NamesTakenLookup;
}

export function useNameDialog({
  sessionId,
  drivePort,
  stateRef,
  mountedRef,
  updateFiles,
  announce,
  finishBatch,
  handleWriteError,
  namesTaken,
}: UseNameDialogOptions) {
  const [nameDialog, setNameDialog] = useState<{
    mode: "create" | "rename";
    entryId?: string;
    entryKind: "file" | "folder";
    initialValue?: string;
    origin: HTMLElement | null;
  } | null>(null);
  const [writeError, setWriteError] = useState<string | null>(null);
  const nameInFlight = useRef(false);
  const [nameBusy, setNameBusy] = useState(false);

  const nameCheck = useNameCheck({
    open: nameDialog !== null,
    sessionId,
    mode: nameDialog?.mode ?? "create",
    entryId: nameDialog?.entryId,
    entryKind: nameDialog?.entryKind ?? "folder",
    initialValue: nameDialog?.initialValue ?? "",
    parentId: stateRef.current.parentId,
    drivePort,
    namesTaken,
  });
  const { reportDraft, setServerConflict } = nameCheck;

  const openNameDialog = useCallback((mode: "create" | "rename", entry?: DriveEntry, origin: HTMLElement | null = null) => {
    setWriteError(null);
    setNameDialog(
      mode === "rename" && entry
        ? { mode, entryId: entry.id, entryKind: entry.kind, initialValue: entry.name, origin }
        : { mode, entryKind: "folder", origin },
    );
  }, []);

  const reportNameDraft = useCallback((draft: string) => {
    setWriteError(null);
    reportDraft(draft);
  }, [reportDraft]);

  const submitName = useCallback(async (name: string) => {
    if (!nameDialog || nameInFlight.current) return;
    const { mode, entryId } = nameDialog;
    const typedName = name.trim();
    const parentId = stateRef.current.parentId;
    const input = { expectedSessionId: sessionId, requestId: newRequestId() };
    const original = entryId ? stateRef.current.items.find((item) => item.id === entryId) : undefined;
    const pendingId = `${input.requestId}:${entryId ?? "new"}`;
    setWriteError(null);
    if (mode === "rename" && original) {
      updateFiles((prev) => beginOptimisticFilesOperation(prev, pendingId, { id: pendingId, kind: "patch", entry: original, patch: { name: typedName } }));
      announce(zhCN.files.renamedToast);
    }
    if (mode === "create") {
      const pendingEntry: DriveEntry = {
        id: `pending:${input.requestId}`, name: typedName, kind: "folder", category: "folder",
        sizeBytes: null, modifiedAt: null, starred: false,
      };
      updateFiles((prev) => beginOptimisticFilesOperation(prev, pendingId, { id: pendingId, kind: "add", entry: pendingEntry }));
    }
    nameInFlight.current = true;
    setNameBusy(true);
    try {
      const outcome = mode === "create"
        ? await drivePort.createFolder?.({ ...input, parentId, name: typedName })
        : entryId ? await drivePort.renameEntry?.({ ...input, entryId, newName: typedName }) : undefined;
      if (!outcome || !mountedRef.current) return;
      if (outcome.status === "name_conflict") {
        updateFiles((prev) => rollbackOptimisticFilesOperation(prev, [pendingId]));
        setServerConflict(typedName, outcome.suggestedName);
        return;
      }
      setNameDialog(null);
      if (outcome.status === "created") {
        // BRW-B24 + FB-03: swap the pending row for the created entry at its sorted index
        // and floor it against a stale in-flight localOnly response.
        updateFiles((prev) => prev.parentId !== parentId
          ? prev
          : settleCreatedFilesEntry(prev, `pending:${input.requestId}`, pendingId, outcome.entry));
        // §9 T0: the new folder appears in place; announce politely instead of a toast.
        announce(zhCN.files.folderCreatedToast);
      } else {
        updateFiles((prev) => settleOptimisticFilesOperation(prev, [pendingId]));
      }
    } catch (error) {
      const parsed = parseDrivePortError(error);
      if (parsed.retry === "reconcile" && parsed.operationId && mountedRef.current) {
        setNameDialog(null);
        finishBatch("name", [{ entryId: entryId ?? typedName, name: typedName, outcome: "unknown", operationId: parsed.operationId }],
          null, parentId, false, parsed.operationId, pendingId);
        return;
      }
      updateFiles((prev) => rollbackOptimisticFilesOperation(prev, [pendingId]));
      if (isSessionChangedError(error)) {
        handleWriteError(error);
        return;
      }
      if (mountedRef.current) setWriteError(resolveMessage(parsed.messageKey));
    } finally {
      nameInFlight.current = false;
      if (mountedRef.current) setNameBusy(false);
    }
  }, [announce, drivePort, finishBatch, handleWriteError, mountedRef, nameDialog, sessionId, setServerConflict, stateRef, updateFiles]);

  return {
    nameDialog,
    setNameDialog,
    nameError: writeError ?? nameCheck.error,
    nameBusy,
    nameSuggestion: nameCheck.suggestion,
    nameBlocked: nameCheck.blocked,
    reportNameDraft,
    openNameDialog,
    submitName,
  };
}
