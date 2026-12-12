import type { DriveEntry } from "../../src/features/files";
import type {
  EnqueueResult,
  PartialFailure,
  TransferEvent,
  TransferPort,
  TransferSnapshot,
  TransferTask,
  TransferUpdate,
} from "../../src/features/transfers";
import { fixtureEntries, folderFiles, type driveFixtures } from "../fixtures/drive";

export interface SyntheticTransferOptions {
  scenario: string;
  baseDelayMs?: number;
  accountFor: (expectedSessionId: string) => string;
  seedTasks?: TransferTask[];
  records?: typeof driveFixtures;
}

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export function createSyntheticTransferPort(options: SyntheticTransferOptions): {
  transferPort: TransferPort;
  canDownload: boolean;
} {
  const baseDelay = options.baseDelayMs ?? 60;
  const canDownload = options.scenario !== "transfer-capability-off";
  let revision = 0;
  let transferSeq = 0;
  let grantSeq = 0;
  let tasksAccount: string | null = null;
  let seeded = false;
  let failedOnce = false;
  let destFailedOnce = false;
  let deleteFailedOnce = false;
  const tasks = new Map<string, TransferTask>();
  const timers = new Map<string, number[]>();
  const listeners = new Set<(event: TransferEvent) => void>();
  const replays = new Map<string, { key: string; result: EnqueueResult }>();

  const clearTimers = (id: string) => {
    for (const timer of timers.get(id) ?? []) window.clearTimeout(timer);
    timers.delete(id);
  };

  const snapshot = (sessionId: string): TransferSnapshot => ({
    sessionId,
    revision,
    tasks: [...tasks.values()].map((task) => ({ ...task })),
  });

  const emitDelta = (sessionId: string, update: TransferUpdate) => {
    revision += 1;
    const event: TransferEvent = { kind: "delta", sessionId, revision, update };
    for (const listener of listeners) listener(event);
  };

  const emitSnapshot = (sessionId: string) => {
    revision += 1;
    const event: TransferEvent = { kind: "snapshot", ...snapshot(sessionId) };
    for (const listener of listeners) listener(event);
  };

  const updateTask = (sessionId: string, task: TransferTask) => {
    tasks.set(task.transferId, task);
    emitDelta(sessionId, { type: "task", task: { ...task } });
  };

  const removeTask = (sessionId: string, id: string) => {
    clearTimers(id);
    tasks.delete(id);
    emitDelta(sessionId, { type: "removed", transferId: id });
  };

  const ensureAccount = (expectedSessionId: string) => {
    const account = options.accountFor(expectedSessionId);
    if (tasksAccount !== account) {
      for (const id of [...timers.keys()]) clearTimers(id);
      tasks.clear();
      replays.clear();
      tasksAccount = account;
      seeded = false;
    }
    return account;
  };

  const seedTasks = (sessionId: string) => {
    // "ui-active-transfers" (UI restyle golden): same seed, but the running task stays running so the
    // in-progress states (sidebar badge, logout confirmation) are reproducible.
    if (seeded || (!options.seedTasks && options.scenario !== "transfer-mixed" && options.scenario !== "ui-active-transfers")) return;
    seeded = true;
    const seed: TransferTask[] = options.seedTasks ?? [
      {
        transferId: "preview-transfer-1", sourceEntryId: "fixture-image-1", name: "海岸日出.jpg",
        category: "image", transferredBytes: 5803867, totalBytes: 12897484, speedBytesPerSec: 262144,
        state: "running", destinationLabel: "下载", completedAt: null, canDeleteLocalFile: false,
      },
      {
        transferId: "preview-transfer-2", sourceEntryId: "fixture-doc-1", name: "拍摄清单.pdf",
        category: "doc", transferredBytes: 4246732, totalBytes: 8493465, speedBytesPerSec: null,
        state: "paused", destinationLabel: "下载", completedAt: null, canDeleteLocalFile: false,
      },
      {
        transferId: "preview-transfer-3", sourceEntryId: "fixture-archive-1", name: "配乐参考.zip",
        category: "archive", transferredBytes: 11167334, totalBytes: 44669337, speedBytesPerSec: null,
        state: "failed", destinationLabel: "下载", completedAt: null, canDeleteLocalFile: false,
        error: { code: "network_failed", messageKey: "transfer.source_failed", retry: "manual" },
      },
      {
        transferId: "preview-transfer-4", sourceEntryId: "travel-img-1", name: "海湾清晨.jpg",
        category: "image", transferredBytes: 7864320, totalBytes: 7864320, speedBytesPerSec: null,
        state: "completed", destinationLabel: "下载", completedAt: "2026-11-22T19:30:00+08:00",
        canDeleteLocalFile: true,
      },
      {
        transferId: "preview-transfer-5", sourceEntryId: "travel-doc-1", name: "拍摄笔记.md",
        category: "doc", transferredBytes: 14336, totalBytes: 14336, speedBytesPerSec: null,
        state: "completed", destinationLabel: "下载", completedAt: "2026-11-22T18:05:00+08:00",
        canDeleteLocalFile: true,
      },
    ];
    for (const task of seed) tasks.set(task.transferId, task);
    transferSeq = seed.length;
    if (options.scenario === "transfer-mixed") scheduleRunning(sessionId, "preview-transfer-1");
  };

  const scheduleRunning = (sessionId: string, id: string) => {
    const tick = window.setInterval(() => {
      const current = tasks.get(id);
      if (!current || current.state !== "running") return;
      const total = current.totalBytes ?? 1048576;
      const next = Math.min(total, current.transferredBytes + Math.max(1, Math.floor(total / 8)));
      if (options.scenario === "transfer-fail-once" && !failedOnce && next >= total / 2) {
        failedOnce = true;
        clearTimers(id);
        updateTask(sessionId, {
          ...current, state: "failed", speedBytesPerSec: null,
          error: { code: "network_failed", messageKey: "transfer.source_failed", retry: "manual" },
        });
        return;
      }
      if (next >= total) {
        clearTimers(id);
        updateTask(sessionId, {
          ...current, transferredBytes: total, totalBytes: total, state: "completed",
          speedBytesPerSec: null, completedAt: new Date().toISOString(), canDeleteLocalFile: true,
        });
      } else {
        updateTask(sessionId, { ...current, transferredBytes: next, totalBytes: total, speedBytesPerSec: 262144 });
      }
    }, 250);
    timers.set(id, [...(timers.get(id) ?? []), tick]);
  };

  const scheduleQueued = (sessionId: string, id: string) => {
    const start = window.setTimeout(() => {
      const task = tasks.get(id);
      if (!task || task.state !== "queued") return;
      updateTask(sessionId, { ...task, state: "running", speedBytesPerSec: 262144 });
      scheduleRunning(sessionId, id);
    }, 120);
    timers.set(id, [...(timers.get(id) ?? []), start]);
  };

  const transferPort: TransferPort = {
    async getSnapshot({ expectedSessionId }) {
      await wait(baseDelay);
      ensureAccount(expectedSessionId);
      seedTasks(expectedSessionId);
      return snapshot(expectedSessionId);
    },

    subscribe({ expectedSessionId, onEvent }) {
      listeners.add(onEvent);
      const first = window.setTimeout(() => {
        try {
          ensureAccount(expectedSessionId);
          seedTasks(expectedSessionId);
          onEvent({ kind: "snapshot", ...snapshot(expectedSessionId) });
        } catch {
          // session fence: stale session subscriptions stay silent
        }
      }, 0);
      return () => {
        listeners.delete(onEvent);
        window.clearTimeout(first);
      };
    },

    async prepareDestination({ expectedSessionId }) {
      await wait(baseDelay);
      ensureAccount(expectedSessionId);
      if (options.scenario === "transfer-dest-unavailable" && !destFailedOnce) {
        destFailedOnce = true;
        throw { code: "destination_unavailable", messageKey: "transfer.destination_unavailable", retry: "manual" };
      }
      grantSeq += 1;
      return { destinationGrant: `preview-grant-${grantSeq}`, destinationLabel: "下载" };
    },

    async pickDestination({ expectedSessionId }) {
      await wait(baseDelay);
      ensureAccount(expectedSessionId);
      if (options.scenario === "transfer-pick-cancel") return { cancelled: true };
      grantSeq += 1;
      return { cancelled: false, destination: { destinationGrant: `preview-grant-${grantSeq}`, destinationLabel: "桌面" } };
    },

    async enqueueDownload({ entryIds, destinationGrant, expectedSessionId, requestId }) {
      await wait(baseDelay);
      const account = ensureAccount(expectedSessionId);
      if (!canDownload) {
        throw { code: "unsupported_capability", messageKey: "ipc.unsupported_capability", retry: "none" };
      }
      // UX-01 acceptance: the enqueue fails after the optimistic row is shown, so it settles to 「未加入」.
      if (options.scenario === "transfer-enqueue-fail") {
        throw { code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" };
      }
      const key = `${entryIds.join(",")}|${destinationGrant}`;
      const replay = replays.get(requestId);
      if (replay) {
        if (replay.key === key) return replay.result;
        throw { code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" };
      }
      const catalog = fixtureEntries(account, options.records);
      const partialFailures: PartialFailure[] = [];
      const files: DriveEntry[] = [];
      const seen = new Set<string>();
      for (const entryId of entryIds) {
        const entry = catalog.find((item) => item.id === entryId);
        if (!entry) {
          partialFailures.push({ entryId, name: entryId, code: "drive_not_found" });
          continue;
        }
        const expanded = entry.kind === "folder" ? folderFiles(account, entry.id, options.records) : [entry];
        for (const file of expanded) {
          if (!seen.has(file.id)) {
            seen.add(file.id);
            files.push(file);
          }
        }
      }
      const usedNames = new Set([...tasks.values()].map((task) => task.name));
      const acceptedTransferIds: string[] = [];
      for (const file of files) {
        transferSeq += 1;
        const transferId = `preview-transfer-${transferSeq}`;
        let name = file.name;
        for (let n = 1; usedNames.has(name); n += 1) {
          const dot = file.name.lastIndexOf(".");
          name = dot > 0 ? `${file.name.slice(0, dot)} (${n})${file.name.slice(dot)}` : `${file.name} (${n})`;
        }
        usedNames.add(name);
        tasks.set(transferId, {
          transferId, sourceEntryId: file.id, name, category: file.category,
          transferredBytes: 0, totalBytes: file.sizeBytes, speedBytesPerSec: null,
          state: "queued", destinationLabel: "下载", completedAt: null, canDeleteLocalFile: false,
        });
        acceptedTransferIds.push(transferId);
      }
      emitSnapshot(expectedSessionId);
      const result: EnqueueResult = {
        acceptedTransferIds,
        snapshot: snapshot(expectedSessionId),
        partialFailures,
      };
      replays.set(requestId, { key, result });
      for (const id of acceptedTransferIds) scheduleQueued(expectedSessionId, id);
      return result;
    },

    async controlTask({ transferIds, action, expectedSessionId }) {
      await wait(baseDelay);
      ensureAccount(expectedSessionId);
      if (!canDownload && (action === "resume" || action === "retry")) {
        throw { code: "unsupported_capability", messageKey: "ipc.unsupported_capability", retry: "none" };
      }
      let skippedCount = 0;
      for (const id of transferIds) {
        const task = tasks.get(id);
        if (!task) {
          skippedCount += 1;
          continue;
        }
        if (action === "pause" && (task.state === "queued" || task.state === "running")) {
          clearTimers(id);
          if (task.state === "queued") {
            updateTask(expectedSessionId, { ...task, state: "paused", speedBytesPerSec: null });
          } else {
            updateTask(expectedSessionId, { ...task, state: "pausing" });
            const settle = window.setTimeout(() => {
              const current = tasks.get(id);
              if (current?.state === "pausing") {
                updateTask(expectedSessionId, { ...current, state: "paused", speedBytesPerSec: null });
              }
            }, 150);
            timers.set(id, [...(timers.get(id) ?? []), settle]);
          }
        } else if (action === "resume" && task.state === "paused") {
          updateTask(expectedSessionId, { ...task, state: "queued" });
          scheduleQueued(expectedSessionId, id);
        } else if (action === "retry" && task.state === "failed") {
          const { error: _error, ...rest } = task;
          updateTask(expectedSessionId, { ...rest, state: "queued" });
          scheduleQueued(expectedSessionId, id);
        } else if (action === "cancel" && (task.state === "queued" || task.state === "running" || task.state === "pausing")) {
          removeTask(expectedSessionId, id);
        } else {
          skippedCount += 1;
        }
      }
      emitSnapshot(expectedSessionId);
      return { snapshot: snapshot(expectedSessionId), skippedCount };
    },

    async removeRecords({ transferIds, deleteLocalFiles, expectedSessionId }) {
      await wait(baseDelay);
      ensureAccount(expectedSessionId);
      const selected = transferIds.map((id) => tasks.get(id)).filter((task): task is TransferTask => Boolean(task));
      if (selected.some((task) => task.state === "queued" || task.state === "running" || task.state === "pausing")) {
        throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      }
      const missingLocalFileNames: string[] = [];
      const failedFileDeletes: { transferId: string; name: string; code: string }[] = [];
      for (const task of selected) {
        if (deleteLocalFiles && task.state === "completed") {
          if (!task.canDeleteLocalFile) {
            failedFileDeletes.push({ transferId: task.transferId, name: task.name, code: "ownership_unconfirmed" });
          } else if (options.scenario === "transfer-missing-file") {
            missingLocalFileNames.push(task.name);
          } else if (options.scenario === "transfer-delete-fail" && !deleteFailedOnce) {
            deleteFailedOnce = true;
            failedFileDeletes.push({ transferId: task.transferId, name: task.name, code: "file_failed" });
            continue;
          }
        }
        removeTask(expectedSessionId, task.transferId);
      }
      emitSnapshot(expectedSessionId);
      return { snapshot: snapshot(expectedSessionId), missingLocalFileNames, failedFileDeletes };
    },

    async reveal({ transferId, expectedSessionId }) {
      await wait(baseDelay);
      ensureAccount(expectedSessionId);
      const task = tasks.get(transferId);
      if (!task || task.state !== "completed") {
        throw { code: "transfer_not_found", messageKey: "transfer.not_found", retry: "none" };
      }
      return options.scenario === "transfer-missing-file"
        ? { status: "missing_or_replaced", targetName: task.name }
        : { status: "revealed", targetName: task.name };
    },
  };

  return { transferPort, canDownload };
}
