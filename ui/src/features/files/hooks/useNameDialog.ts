import { useAwayNotice } from "../../../components/feedback/useAwayNotice";
import { useCallback, useRef, useState, type MutableRefObject } from "react";
import { newRequestId } from "../../../domain/id";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { NamesTakenLookup } from "../../../domain/namesTaken";
import type { BatchKind } from "../dialogs/BatchDialogs";
import { beginOptimisticFilesOperation, parseDrivePortError, rollbackOptimisticFilesOperation, settleCreatedFilesEntry, settleOptimisticFilesOperation } from "../state/reducer";
import type { BatchItemResult, DriveEntry, DrivePort, FilesState } from "../state/types";
import { useNameCheck } from "./useNameCheck";

export interface NameDialogState {
  mode: "create" | "rename";
  entryId?: string;
  entryKind: "file" | "folder";
  initialValue?: string;
  draftValue?: string;
  error?: string | null;
  suggestion?: string | null;
  blocked?: boolean;
  parentId: string | null;
  origin: HTMLElement | null;
}

interface UseNameDialogOptions {
  sessionId: string;
  active?: boolean;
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

function takenErrorText(kind: "file" | "folder"): string {
  return kind === "folder" ? zhCN.files.nameTakenFolder : zhCN.files.nameTakenFile;
}

function nameFailedNotice(mode: "create" | "rename", name: string, reason: string): string {
  return mode === "create"
    ? zhCN.files.nameCreateFailedNotice(name, reason)
    : zhCN.files.nameRenameFailedNotice(name, reason);
}

export function useNameDialog({
  sessionId,
  active = true,
  drivePort,
  stateRef,
  mountedRef,
  updateFiles,
  announce,
  finishBatch,
  handleWriteError,
  namesTaken,
}: UseNameDialogOptions) {
  const { activeRef, failAway } = useAwayNotice(active);
  const [nameDialog, setNameDialog] = useState<NameDialogState | null>(null);
  const nameDialogRef = useRef<NameDialogState | null>(null);
  nameDialogRef.current = nameDialog;
  const sessionRef = useRef(sessionId);
  sessionRef.current = sessionId;
  const submittedRef = useRef<NameDialogState | null>(null);

  const nameCheck = useNameCheck({
    open: nameDialog !== null,
    sessionId,
    mode: nameDialog?.mode ?? "create",
    entryId: nameDialog?.entryId,
    entryKind: nameDialog?.entryKind ?? "folder",
    initialValue: nameDialog?.initialValue ?? "",
    initialDraft: nameDialog?.draftValue,
    initialError: nameDialog?.error ?? null,
    initialSuggestion: nameDialog?.suggestion ?? null,
    initialBlocked: nameDialog?.blocked ?? false,
    parentId: nameDialog?.parentId ?? stateRef.current.parentId,
    drivePort,
    namesTaken,
  });
  const { reportDraft, lookedUpSuggestion } = nameCheck;

  const openNameDialog = useCallback((mode: "create" | "rename", entry?: DriveEntry, origin: HTMLElement | null = null) => {
    const next: NameDialogState = mode === "rename" && entry
      ? { mode, entryId: entry.id, entryKind: entry.kind, initialValue: entry.name, parentId: stateRef.current.parentId, origin }
      : { mode, entryKind: "folder", parentId: stateRef.current.parentId, origin };
    nameDialogRef.current = next;
    setNameDialog(next);
  }, [stateRef]);

  const reportNameDraft = useCallback((draft: string) => {
    reportDraft(draft);
  }, [reportDraft]);

  const restoreOrNotify = useCallback((pendingId: string, restored: NameDialogState, message: string) => {
    const anyDialogOpen = typeof document !== "undefined"
      && document.querySelector("dialog[open], [role='dialog']") !== null;
    if (
      mountedRef.current
      && activeRef.current
      && stateRef.current.parentId === restored.parentId
      && nameDialogRef.current === null
      && !anyDialogOpen
    ) {
      nameDialogRef.current = restored;
      setNameDialog(restored);
      return;
    }
    const shownName = restored.mode === "rename"
      ? (restored.initialValue ?? restored.draftValue ?? "")
      : (restored.draftValue ?? restored.initialValue ?? "");
    const noticeMessage = nameFailedNotice(restored.mode, shownName, message);
    failAway(sessionId, {
      replaceKey: `name:${pendingId}`,
      message: noticeMessage,
      ...(mountedRef.current ? {
        action: {
          label: zhCN.files.viewAction,
          onClick: () => {
            const reopened: NameDialogState = { ...restored, origin: null };
            nameDialogRef.current = reopened;
            setNameDialog(reopened);
          },
        },
      } : {}),
    });
  }, [activeRef, failAway, mountedRef, sessionId, stateRef]);

  const submitName = useCallback(async (name: string) => {
    const dialog = nameDialogRef.current;
    if (!dialog || submittedRef.current === dialog) return;
    submittedRef.current = dialog;
    const { mode, entryId, entryKind, initialValue = "", parentId, origin } = dialog;
    const typedName = name.trim();
    const requestSession = sessionId;
    const input = { expectedSessionId: requestSession, requestId: newRequestId() };
    const original = entryId ? stateRef.current.items.find((item) => item.id === entryId) : undefined;
    const pendingId = `${input.requestId}:${entryId ?? "new"}`;
    if (mode === "rename" && original && stateRef.current.parentId === parentId) {
      updateFiles((prev) => prev.parentId !== parentId
        ? prev
        : beginOptimisticFilesOperation(prev, pendingId, { id: pendingId, kind: "patch", entry: original, patch: { name: typedName } }));
      announce(zhCN.files.renamedToast);
    }
    if (mode === "create" && stateRef.current.parentId === parentId) {
      const pendingEntry: DriveEntry = {
        id: `pending:${input.requestId}`, name: typedName, kind: "folder", category: "folder",
        sizeBytes: null, modifiedAt: null, starred: false,
      };
      updateFiles((prev) => prev.parentId !== parentId
        ? prev
        : beginOptimisticFilesOperation(prev, pendingId, { id: pendingId, kind: "add", entry: pendingEntry }));
    }
    // Asked before the dialog closes: closing clears the lookup.
    const freeName = lookedUpSuggestion(typedName);
    // LC-128 R2: close in the frame of the press; the optimistic row stays until the answer.
    nameDialogRef.current = null;
    setNameDialog(null);
    try {
      const outcome = mode === "create"
        ? await drivePort.createFolder?.({ ...input, parentId, name: typedName })
        : entryId ? await drivePort.renameEntry?.({ ...input, entryId, newName: typedName }) : undefined;
      if (!outcome || sessionRef.current !== requestSession) return;
      if (outcome.status === "name_conflict") {
        if (mountedRef.current) updateFiles((prev) => rollbackOptimisticFilesOperation(prev, [pendingId]));
        const errorText = takenErrorText(entryKind);
        restoreOrNotify(pendingId, {
          mode,
          entryId,
          entryKind,
          initialValue,
          draftValue: typedName,
          error: errorText,
          suggestion: freeName ?? outcome.suggestedName,
          blocked: true,
          parentId,
          origin,
        }, errorText);
        return;
      }
      if (!mountedRef.current) return;
      if (outcome.status === "created") {
        // BRW-B24 + FB-03: swap the pending row for the created entry at its sorted index
        // and floor it against a stale in-flight localOnly response.
        const inOriginFolder = stateRef.current.parentId === parentId;
        updateFiles((prev) => prev.parentId !== parentId
          ? settleOptimisticFilesOperation(prev, [pendingId])
          : settleCreatedFilesEntry(prev, `pending:${input.requestId}`, pendingId, outcome.entry));
        // §9 T0: the new folder appears in place; announce politely instead of a toast.
        announce(inOriginFolder ? zhCN.files.folderCreatedToast : zhCN.files.folderCreatedNamedToast(typedName));
      } else {
        const inOriginFolder = stateRef.current.parentId === parentId;
        updateFiles((prev) => settleOptimisticFilesOperation(prev, [pendingId]));
        if (!inOriginFolder && mode === "rename") {
          announce(zhCN.files.renamedToToast(typedName));
        }
      }
    } catch (error) {
      const parsed = parseDrivePortError(error);
      if (parsed.retry === "reconcile" && parsed.operationId && mountedRef.current && sessionRef.current === requestSession) {
        finishBatch("name", [{ entryId: entryId ?? typedName, name: typedName, outcome: "unknown", operationId: parsed.operationId }],
          null, parentId, false, parsed.operationId, pendingId);
        return;
      }
      if (mountedRef.current) updateFiles((prev) => rollbackOptimisticFilesOperation(prev, [pendingId]));
      if (isSessionChangedError(error)) {
        if (mountedRef.current) handleWriteError(error);
        return;
      }
      if (sessionRef.current === requestSession) {
        const message = resolveMessage(parsed.messageKey);
        restoreOrNotify(pendingId, {
          mode,
          entryId,
          entryKind,
          initialValue,
          draftValue: typedName,
          error: message,
          suggestion: null,
          blocked: false,
          parentId,
          origin,
        }, message);
      }
    } finally {
      if (submittedRef.current === dialog) submittedRef.current = null;
    }
  }, [announce, drivePort, finishBatch, handleWriteError, lookedUpSuggestion, mountedRef, restoreOrNotify, sessionId, stateRef, updateFiles]);

  return {
    nameDialog,
    setNameDialog,
    nameError: nameCheck.error,
    nameSuggestion: nameCheck.suggestion,
    nameBlocked: nameCheck.blocked,
    reportNameDraft,
    openNameDialog,
    submitName,
  };
}
