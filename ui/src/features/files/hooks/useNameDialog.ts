import { useCallback, useRef, useState, type MutableRefObject } from "react";
import { newRequestId } from "../../../domain/id";
import { zhCN } from "../../../locales/zh-CN";
import type { BatchKind } from "../dialogs/BatchDialogs";
import { beginDirectoryNavigation, parseDrivePortError, patchFilesEntry } from "../state/reducer";
import type { BatchItemResult, DriveEntry, DrivePort, FilesState } from "../state/types";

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
  ) => void;
  handleWriteError: (error: unknown) => void;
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
}: UseNameDialogOptions) {
  const [nameDialog, setNameDialog] = useState<{
    mode: "create" | "rename"; entryId?: string; initialValue?: string; origin: HTMLElement | null;
  } | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  const nameInFlight = useRef(false);
  const [nameBusy, setNameBusy] = useState(false);
  const [nameSuggestion, setNameSuggestion] = useState<string | null>(null);

  const openNameDialog = useCallback((mode: "create" | "rename", entry?: DriveEntry, origin: HTMLElement | null = null) => {
    setNameError(null);
    setNameSuggestion(null);
    setNameDialog(
      mode === "rename" && entry
        ? { mode, entryId: entry.id, initialValue: entry.name, origin }
        : { mode, origin },
    );
  }, []);

  const submitName = useCallback(async (name: string) => {
    if (!nameDialog || nameInFlight.current) return;
    const { mode, entryId } = nameDialog;
    const parentId = stateRef.current.parentId;
    const input = { expectedSessionId: sessionId, requestId: newRequestId() };
    nameInFlight.current = true;
    setNameBusy(true);
    try {
      const outcome = mode === "create"
        ? await drivePort.createFolder?.({ ...input, parentId, name })
        : entryId ? await drivePort.renameEntry?.({ ...input, entryId, newName: name }) : undefined;
      if (!outcome || !mountedRef.current) return;
      if (outcome.status === "name_conflict") {
        setNameError("该位置已存在同名条目。");
        setNameSuggestion(outcome.suggestedName);
        return;
      }
      setNameDialog(null);
      if (outcome.status === "created") {
        updateFiles((prev) => prev.parentId !== parentId ? prev : beginDirectoryNavigation(prev, {
          parentId: outcome.entry.id,
          breadcrumbs: [...prev.breadcrumbs, { id: outcome.entry.id, name: outcome.entry.name }],
        }));
        // §9 T0: the new folder appears in place; announce politely instead of a toast.
        announce(zhCN.files.folderCreatedToast);
      } else {
        updateFiles((prev) => patchFilesEntry(prev, outcome.entry.id, { name: outcome.entry.name }));
        announce(zhCN.files.renamedToast);
      }
    } catch (error) {
      const parsed = parseDrivePortError(error);
      if (parsed.retry === "reconcile" && parsed.operationId && mountedRef.current) {
        setNameDialog(null);
        finishBatch("name", [{ entryId: entryId ?? name, name, outcome: "unknown", operationId: parsed.operationId }],
          null, parentId, false, parsed.operationId);
      } else {
        handleWriteError(error);
      }
    } finally {
      nameInFlight.current = false;
      if (mountedRef.current) setNameBusy(false);
    }
  }, [announce, drivePort, finishBatch, handleWriteError, mountedRef, nameDialog, sessionId, stateRef, updateFiles]);

  return {
    nameDialog,
    setNameDialog,
    nameError,
    nameBusy,
    nameSuggestion,
    openNameDialog,
    submitName,
  };
}
