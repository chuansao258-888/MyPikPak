import { useCallback, useEffect, useMemo, useState, type MutableRefObject } from "react";
import type { TarPackInput, TarPackResult, TarTaskSnapshot } from "../../../domain/cloud";
import { newRequestId } from "../../../domain/id";
import type { FilesState } from "../state/types";

interface UseTarPackOptions {
  sessionId: string;
  stateRef: MutableRefObject<FilesState>;
  mountedRef: MutableRefObject<boolean>;
  tarTasks: TarTaskSnapshot[];
  createTarPack?: (input: TarPackInput) => Promise<TarPackResult>;
  getTarStatus?: (input: { operationId: string; expectedSessionId: string }) => Promise<TarTaskSnapshot>;
  onTarStatusResolved?: (operationId: string, snapshot: TarTaskSnapshot) => void;
  handleWriteError: (error: unknown) => void;
}

export function useTarPack({
  sessionId,
  stateRef,
  mountedRef,
  tarTasks,
  createTarPack,
  getTarStatus,
  onTarStatusResolved,
  handleWriteError,
}: UseTarPackOptions) {
  const [tarDialog, setTarDialog] = useState<{ entryIds: string[]; originFolderId: string | null; origin: HTMLElement | null } | null>(null);
  const [tarBusy, setTarBusy] = useState(false);
  const [reconcilingTarIds, setReconcilingTarIds] = useState<Set<string>>(() => new Set());
  const [localTarOverrides, setLocalTarOverrides] = useState<Record<string, TarTaskSnapshot>>({});

  useEffect(() => {
    setReconcilingTarIds(new Set());
    setLocalTarOverrides({});
  }, [sessionId]);

  const visibleTarTasks = useMemo(
    () => tarTasks.map((task) => {
      const override = localTarOverrides[task.operationId];
      return override && override.operationId === task.operationId ? override : task;
    }),
    [tarTasks, localTarOverrides],
  );

  const reconcileTarTask = useCallback(
    async (operationId: string) => {
      if (!getTarStatus || reconcilingTarIds.has(operationId)) return;
      setReconcilingTarIds((previous) => new Set(previous).add(operationId));
      try {
        const snapshot = await getTarStatus({ operationId, expectedSessionId: sessionId });
        if (!mountedRef.current || snapshot.operationId !== operationId) return;
        if (onTarStatusResolved) {
          onTarStatusResolved(operationId, snapshot);
        } else {
          setLocalTarOverrides((previous) => ({ ...previous, [operationId]: snapshot }));
        }
      } catch (error) {
        if (!mountedRef.current) return;
        handleWriteError(error);
      } finally {
        if (mountedRef.current) {
          setReconcilingTarIds((previous) => {
            if (!previous.has(operationId)) return previous;
            const next = new Set(previous);
            next.delete(operationId);
            return next;
          });
        }
      }
    },
    [getTarStatus, handleWriteError, mountedRef, onTarStatusResolved, reconcilingTarIds, sessionId],
  );

  const openTarDialog = useCallback((origin: HTMLElement | null) => {
    if (!createTarPack) return;
    const current = stateRef.current;
    const entryIds = [...current.selectedIds];
    if (entryIds.length) setTarDialog({ entryIds, originFolderId: current.parentId, origin });
  }, [createTarPack, stateRef]);

  const submitTar = useCallback(async (fileName: string) => {
    const request = tarDialog;
    if (!request || !createTarPack || tarBusy) return;
    setTarBusy(true);
    try {
      await createTarPack({
        entryIds: request.entryIds,
        originFolderId: request.originFolderId,
        fileName,
        expectedSessionId: sessionId,
        requestId: newRequestId(),
      });
      if (mountedRef.current) setTarDialog(null);
    } catch (error) {
      handleWriteError(error);
      if (mountedRef.current) setTarDialog(null);
    } finally {
      if (mountedRef.current) setTarBusy(false);
    }
  }, [createTarPack, handleWriteError, mountedRef, sessionId, tarBusy, tarDialog]);

  return {
    tarDialog,
    setTarDialog,
    tarBusy,
    reconcilingTarIds,
    visibleTarTasks,
    reconcileTarTask,
    openTarDialog,
    submitTar,
  };
}
