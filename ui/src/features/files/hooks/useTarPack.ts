import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import type { TarPackInput, TarPackResult, TarTaskSnapshot } from "../../../domain/cloud";
import { newRequestId } from "../../../domain/id";
import { isOutcomeUnknownError, isSessionChangedError, isTimeoutError } from "../../../domain/portError";
import { useStepAsideNotice, type StepAsidePublish } from "../../../components/feedback/useStepAsideNotice";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { parseDrivePortError } from "../state/parse";
import { beginOptimisticFilesOperation, settleOptimisticFilesOperation } from "../state/reducer";
import { getSelectedEntries } from "../state/selectors";
import { tarRunResults } from "../state/tarResults";
import type { DriveEntry, DrivePortError, FilesState } from "../state/types";
import type { FinishBatch } from "./useBatchOperations";

interface UseTarPackOptions {
  sessionId: string;
  stateRef: MutableRefObject<FilesState>;
  mountedRef: MutableRefObject<boolean>;
  tarTasks: TarTaskSnapshot[];
  createTarPack?: (input: TarPackInput) => Promise<TarPackResult>;
  updateFiles: (updater: (prev: FilesState) => FilesState) => void;
  finishBatch: FinishBatch;
  handleWriteError: (error: unknown) => void;
  onPublishFeedback?: StepAsidePublish;
}

interface TarRequest {
  entries: DriveEntry[];
  originFolderId: string | null;
  origin: HTMLElement | null;
  initialName?: string;
  requestId?: string;
}

export function useTarPack({
  sessionId,
  stateRef,
  mountedRef,
  tarTasks,
  createTarPack,
  updateFiles,
  finishBatch,
  handleWriteError,
  onPublishFeedback,
}: UseTarPackOptions) {
  const [tarDialog, setTarDialog] = useState<TarRequest | null>(null);
  const [tarError, setTarError] = useState<DrivePortError | null>(null);
  const tarDialogRef = useRef<TarRequest | null>(null);
  tarDialogRef.current = tarDialog;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;
  // UI-56: accepted runs wait here for the cloud feed; their end is a toast or the batch notice.
  const runs = useRef<(TarRequest & { requestId: string; result: TarPackResult })[]>([]);
  const attentionIdsRef = useRef<number[]>([]);
  const tarTasksRef = useRef(tarTasks);
  tarTasksRef.current = tarTasks;
  const notices = useStepAsideNotice({ publishFeedback: onPublishFeedback, sessionId });
  const noticesRef = useRef(notices);
  noticesRef.current = notices;

  useEffect(() => {
    runs.current = [];
    for (const id of attentionIdsRef.current) {
      noticesRef.current.dismiss(id);
    }
    attentionIdsRef.current = [];
    setTarError(null);
    setTarDialog(null);
    tarDialogRef.current = null;
  }, [sessionId]);

  /** LC-61: every folder carries the sign 打包中… from the click to the end of the run. */
  const markRows = useCallback((entries: DriveEntry[], requestId: string, running: boolean) => {
    const idOf = (entry: DriveEntry) => `${requestId}:${entry.id}`;
    updateFiles((prev) => running
      ? entries.reduce((next, entry) => beginOptimisticFilesOperation(next, idOf(entry),
          { id: idOf(entry), kind: "patch", entry, patch: {}, action: "pack" }), prev)
      : settleOptimisticFilesOperation(prev, entries.map(idOf)));
  }, [updateFiles]);

  const settleRuns = useCallback(() => {
    runs.current = runs.current.filter(({ entries, originFolderId, requestId, result }) => {
      const task = tarTasksRef.current.find((item) => item.operationId === result.operationId);
      const results = tarRunResults(entries, result, task);
      if (!results) return true;
      markRows(entries, requestId, false);
      finishBatch("pack", results, originFolderId, originFolderId, false, null);
      return false;
    });
  }, [finishBatch, markRows]);
  useEffect(settleRuns, [settleRuns, tarTasks]);

  const openTarDialog = useCallback((origin: HTMLElement | null) => {
    if (!createTarPack) return;
    const { items, selectedIds, parentId } = stateRef.current;
    const entries = getSelectedEntries(items, selectedIds);
    if (entries.length) {
      setTarError(null);
      const next: TarRequest = { entries, originFolderId: parentId, origin };
      tarDialogRef.current = next;
      setTarDialog(next);
    }
  }, [createTarPack, stateRef]);

  const clearTarError = useCallback(() => setTarError(null), []);

  const submitTar = useCallback(async (fileName: string) => {
    const request = tarDialogRef.current;
    if (!request || !createTarPack) return;
    const submittedSession = sessionIdRef.current;
    const requestId = request.requestId ?? newRequestId();
    // Close synchronously so a double press sends nothing and the dialog steps aside at once.
    tarDialogRef.current = null;
    setTarDialog(null);
    setTarError(null);
    markRows(request.entries, requestId, true);
    try {
      const result = await createTarPack({
        entryIds: request.entries.map((entry) => entry.id),
        originFolderId: request.originFolderId,
        fileName,
        expectedSessionId: submittedSession,
        requestId,
      });
      if (!mountedRef.current || !noticesRef.current.isCurrentSession(submittedSession)) return;
      runs.current.push({ ...request, requestId, result });
      settleRuns();
    } catch (error) {
      markRows(request.entries, requestId, false);
      if (isSessionChangedError(error)) {
        handleWriteError(error);
        return;
      }
      if (!mountedRef.current || !noticesRef.current.isCurrentSession(submittedSession)) return;
      const parsed = parseDrivePortError(error);
      const unknown = isOutcomeUnknownError(parsed) || isTimeoutError(parsed);
      const reason = resolveMessage(parsed.messageKey);
      const firstEntry = request.entries[0]?.name ?? "";
      const tarLabel = fileName.trim()
        || (request.entries.length > 1 ? zhCN.files.tarManyLabel(firstEntry, request.entries.length) : firstEntry);
      let noticeId: number | undefined;
      noticeId = noticesRef.current.attention({
        replaceKey: `tar:${requestId}`,
        message: unknown ? zhCN.files.tarUnknownNotice(tarLabel, reason) : zhCN.files.tarFailedNotice(tarLabel, reason),
        kind: unknown ? "partial" : "error",
        tone: unknown ? "warning" : "error",
        action: {
          label: zhCN.shell.app.view,
          onClick: () => {
            noticesRef.current.dismiss(noticeId);
            setTarError(parsed);
            const reopened: TarRequest = {
              ...request,
              initialName: fileName,
              requestId: unknown ? requestId : undefined,
            };
            tarDialogRef.current = reopened;
            setTarDialog(reopened);
          },
        },
      });
      if (noticeId !== undefined) attentionIdsRef.current.push(noticeId);
    }
  }, [createTarPack, handleWriteError, markRows, mountedRef, settleRuns]);

  return { tarDialog, setTarDialog, tarError, clearTarError, openTarDialog, submitTar };
}
