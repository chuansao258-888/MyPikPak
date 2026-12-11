import type { TransferStateName } from "../../features/transfers";

export interface OptimisticTransferState {
  state: TransferStateName;
  since: number;
}

export type OptimisticTransferMap = Map<string, OptimisticTransferState>;

export function applyOptimisticTransfer<T extends { transferId: string; state: string }>(task: T, overrides: OptimisticTransferMap): T {
  const override = overrides.get(task.transferId);
  return override ? { ...task, state: override.state } : task;
}

export function applyOptimisticTransfers<T extends { transferId: string; state: string }>(tasks: T[], overrides: OptimisticTransferMap): T[] {
  return tasks.map((task) => applyOptimisticTransfer(task, overrides));
}

export function setOptimisticTransfer(overrides: OptimisticTransferMap, ids: string[], state: TransferStateName, since = Date.now()): OptimisticTransferMap {
  const next = new Map(overrides);
  for (const id of ids) next.set(id, { state, since });
  return next;
}

export function clearOptimisticTransfers(overrides: OptimisticTransferMap, ids: string[]): OptimisticTransferMap {
  const next = new Map(overrides);
  for (const id of ids) next.delete(id);
  return next;
}

export function expiredOptimisticTransfers(overrides: OptimisticTransferMap, now: number, timeoutMs = 10_000): string[] {
  return [...overrides].filter(([, value]) => now - value.since >= timeoutMs).map(([id]) => id);
}
