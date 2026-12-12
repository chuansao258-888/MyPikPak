import { vi } from "vitest";
import type { TransferPort, TransferSnapshot, TransferStateName, TransferTask } from "../../src/features/transfers";

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((settle, fail) => { resolve = settle; reject = fail; });
  return { promise, resolve, reject };
}

export function task(state: TransferStateName = "running"): TransferTask {
  return {
    transferId: "task-1", sourceEntryId: "entry-1", name: "fixture.bin", category: "other",
    totalBytes: 100, transferredBytes: state === "completed" ? 100 : 25,
    speedBytesPerSec: null, state, destinationLabel: "下载",
    completedAt: state === "completed" ? "2026-11-22T12:00:00Z" : null,
    canDeleteLocalFile: state === "completed",
  };
}

export const snapshot = (revision: number, ...tasks: TransferTask[]): TransferSnapshot =>
  ({ sessionId: "session-1", revision, tasks });

export function port(): TransferPort {
  return {
    prepareDestination: vi.fn().mockResolvedValue({ destinationGrant: "grant", destinationLabel: "下载" }),
    pickDestination: vi.fn().mockResolvedValue({ cancelled: false, destination: { destinationGrant: "other", destinationLabel: "桌面" } }),
    getSnapshot: vi.fn().mockResolvedValue(snapshot(0)),
    subscribe: vi.fn(({ onEvent }: Parameters<TransferPort["subscribe"]>[0]) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    }),
    enqueueDownload: vi.fn().mockResolvedValue({ acceptedTransferIds: [], partialFailures: [], snapshot: snapshot(1) }),
    controlTask: vi.fn().mockResolvedValue({ snapshot: snapshot(1), skippedCount: 0 }),
    removeRecords: vi.fn().mockResolvedValue({ snapshot: snapshot(1), missingLocalFileNames: [], failedFileDeletes: [] }),
    reveal: vi.fn().mockResolvedValue({ status: "missing_or_replaced", targetName: "fixture.bin" }),
  };
}
