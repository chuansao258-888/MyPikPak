import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import type { TarPackInput, TarPackResult, TarTaskSnapshot } from "../../../domain/cloud";
import { newRequestId } from "../../../domain/id";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage } from "../../../locales/zh-CN";
import { parseDrivePortError } from "../state/parse";
import { beginOptimisticFilesOperation, settleOptimisticFilesOperation } from "../state/reducer";
import { getSelectedEntries } from "../state/selectors";
import { tarRunResults } from "../state/tarResults";
import type { DriveEntry, FilesState } from "../state/types";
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
}

interface TarRequest { entries: DriveEntry[]; originFolderId: string | null }

export function useTarPack({
  sessionId,
  stateRef,
  mountedRef,
  tarTasks,
  createTarPack,
  updateFiles,
  finishBatch,
  handleWriteError,
}: UseTarPackOptions) {
  const [tarDialog, setTarDialog] = useState<(TarRequest & { origin: HTMLElement | null }) | null>(null);
  const [tarBusy, setTarBusy] = useState(false);
  const [tarError, setTarError] = useState<string | null>(null);
  // UI-56: accepted runs wait here for the cloud feed; their end is a toast or the batch notice.
  const runs = useRef<(TarRequest & { requestId: string; result: TarPackResult })[]>([]);
  const tarTasksRef = useRef(tarTasks);
  tarTasksRef.current = tarTasks;

  useEffect(() => {
    runs.current = [];
    setTarError(null);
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
      setTarDialog({ entries, originFolderId: parentId, origin });
    }
  }, [createTarPack, stateRef]);

  const clearTarError = useCallback(() => setTarError(null), []);

  const submitTar = useCallback(async (fileName: string) => {
    const request = tarDialog;
    if (!request || !createTarPack || tarBusy) return;
    const requestId = newRequestId();
    setTarError(null);
    setTarBusy(true);
    markRows(request.entries, requestId, true);
    try {
      const result = await createTarPack({
        entryIds: request.entries.map((entry) => entry.id),
        originFolderId: request.originFolderId,
        fileName,
        expectedSessionId: sessionId,
        requestId,
      });
      if (!mountedRef.current) return;
      setTarDialog(null);
      runs.current.push({ ...request, requestId, result });
      settleRuns();
    } catch (error) {
      markRows(request.entries, requestId, false);
      if (isSessionChangedError(error)) {
        handleWriteError(error);
        return;
      }
      if (mountedRef.current) setTarError(resolveMessage(parseDrivePortError(error).messageKey));
    } finally {
      if (mountedRef.current) setTarBusy(false);
    }
  }, [createTarPack, handleWriteError, markRows, mountedRef, sessionId, settleRuns, tarBusy, tarDialog]);

  return { tarDialog, setTarDialog, tarBusy, tarError, clearTarError, openTarDialog, submitTar };
}
