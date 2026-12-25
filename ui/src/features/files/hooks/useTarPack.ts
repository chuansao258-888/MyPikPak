import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import type { TarPackInput, TarPackResult, TarTaskSnapshot } from "../../../domain/cloud";
import { newRequestId } from "../../../domain/id";
import { isSessionChangedError } from "../../../domain/portError";
import { resolveMessage } from "../../../locales/zh-CN";
import { parseDrivePortError } from "../state/parse";
import { getSelectedEntries } from "../state/selectors";
import { tarRunResults, type TarEntry } from "../state/tarResults";
import type { FilesState } from "../state/types";
import type { FinishBatch } from "./useBatchOperations";

interface UseTarPackOptions {
  sessionId: string;
  stateRef: MutableRefObject<FilesState>;
  mountedRef: MutableRefObject<boolean>;
  tarTasks: TarTaskSnapshot[];
  createTarPack?: (input: TarPackInput) => Promise<TarPackResult>;
  finishBatch: FinishBatch;
  handleWriteError: (error: unknown) => void;
}

interface TarRequest { entries: TarEntry[]; originFolderId: string | null }

export function useTarPack({
  sessionId,
  stateRef,
  mountedRef,
  tarTasks,
  createTarPack,
  finishBatch,
  handleWriteError,
}: UseTarPackOptions) {
  const [tarDialog, setTarDialog] = useState<(TarRequest & { origin: HTMLElement | null }) | null>(null);
  const [tarBusy, setTarBusy] = useState(false);
  const [tarError, setTarError] = useState<string | null>(null);
  // UI-56: accepted runs wait here for the cloud feed; their end is a toast or the batch notice.
  const runs = useRef<(TarRequest & { result: TarPackResult })[]>([]);
  const tarTasksRef = useRef(tarTasks);
  tarTasksRef.current = tarTasks;

  useEffect(() => {
    runs.current = [];
    setTarError(null);
  }, [sessionId]);

  const settleRuns = useCallback(() => {
    runs.current = runs.current.filter(({ entries, originFolderId, result }) => {
      const task = tarTasksRef.current.find((item) => item.operationId === result.operationId);
      const results = tarRunResults(entries, result, task);
      if (results) finishBatch("pack", results, originFolderId, originFolderId, false, null);
      return results === null;
    });
  }, [finishBatch]);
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
    setTarError(null);
    setTarBusy(true);
    try {
      const result = await createTarPack({
        entryIds: request.entries.map((entry) => entry.id),
        originFolderId: request.originFolderId,
        fileName,
        expectedSessionId: sessionId,
        requestId: newRequestId(),
      });
      if (!mountedRef.current) return;
      setTarDialog(null);
      runs.current.push({ ...request, result });
      settleRuns();
    } catch (error) {
      if (isSessionChangedError(error)) {
        handleWriteError(error);
        return;
      }
      if (mountedRef.current) setTarError(resolveMessage(parseDrivePortError(error).messageKey));
    } finally {
      if (mountedRef.current) setTarBusy(false);
    }
  }, [createTarPack, handleWriteError, mountedRef, sessionId, settleRuns, tarBusy, tarDialog]);

  return { tarDialog, setTarDialog, tarBusy, tarError, clearTarError, openTarDialog, submitTar };
}
