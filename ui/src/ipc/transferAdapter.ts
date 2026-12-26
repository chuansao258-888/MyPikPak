import { Channel } from "@tauri-apps/api/core";
import {
  parseUploadFolderStreamEvent,
  type DestinationDescriptor,
  type TransferEvent,
  type TransferPort,
  type TransferSnapshot,
  type TransferStateName,
  type TransferTask,
} from "../features/transfers";
import { callIpc, hasCapability, ipcError, normalizeIpcError } from "./client";
import { commands } from "./commands";
import { logUiDiagnostic } from "./diagnostics";
import { type CapabilitySnapshotDto, type TransferEventDto_Deserialize as TransferEventDto, type TransferSnapshotDto_Deserialize as TransferSnapshotDto, type TransferTaskDto_Deserialize as TransferTaskDto } from "./generated/bindings";

const MALFORMED_FOLDER_RESYNC_MIN_MS = 1_000;

function toTask(dto: TransferTaskDto): TransferTask {
  return {
    transferId: dto.transferId,
    ...(dto.queueKind ? { queueKind: dto.queueKind } : {}),
    ...(dto.hashing ? { hashing: true } : {}),
    ...(dto.targetFolderId != null ? { targetFolderId: dto.targetFolderId } : {}),
    ...(dto.sourceReverifyRequired ? { sourceReverifyRequired: true } : {}),
    sourceEntryId: dto.sourceEntryId,
    name: dto.name,
    category: dto.category,
    transferredBytes: dto.transferredBytes,
    totalBytes: dto.totalBytes ?? null,
    speedBytesPerSec: dto.speedBytesPerSec ?? null,
    // "removed" is a persistent tombstone and never projected; the feature parser rejects it.
    state: dto.state as TransferStateName,
    destinationLabel: dto.destinationLabel,
    completedAt: dto.completedAt ?? null,
    canDeleteLocalFile: dto.canDeleteLocalFile,
    ...(dto.error ? {
      error: {
        code: dto.error.code,
        messageKey: dto.error.messageKey,
        retry: dto.error.retry,
        ...(dto.error.operationId ? { operationId: dto.error.operationId } : {}),
      },
    } : {}),
  };
}

function toSnapshot(dto: TransferSnapshotDto): TransferSnapshot {
  return { sessionId: dto.sessionId, revision: dto.revision, tasks: dto.tasks.map(toTask) };
}

type FolderEventKind = { kind: "folders" | "pace" | "folder_scan" };
type CoreTransferEvent = Exclude<TransferEvent, FolderEventKind>;

function toEvent(dto: Exclude<TransferEventDto, FolderEventKind>): CoreTransferEvent {
  if (dto.kind === "snapshot") return { kind: "snapshot", ...toSnapshot(dto) };
  if (dto.kind === "resync_required") {
    return { kind: "resync_required", sessionId: dto.sessionId, revision: dto.revision };
  }
  return {
    kind: "delta",
    sessionId: dto.sessionId,
    revision: dto.revision,
    update: dto.update.type === "removed"
      ? { type: "removed", transferId: dto.update.transferId }
      : { type: "task", task: toTask(dto.update.task) },
  };
}

export function createTransferAdapter(capabilities: CapabilitySnapshotDto) {

  const transferPort: TransferPort = {
    getSnapshot: (input) => callIpc("transfer_get_snapshot", () => commands.transferGetSnapshot(input)).then(toSnapshot),

    subscribe({ expectedSessionId, onEvent, onError }) {
      let active = true;
      let revision = -1;
      let neededRevision = -1;
      let fetching = false;
      let lastMalformedFolderResyncAt = Number.NEGATIVE_INFINITY;
      const buffer = new Map<number, CoreTransferEvent>();

      const establish = (snapshot: TransferSnapshot) => {
        if (snapshot.sessionId !== expectedSessionId || snapshot.revision <= revision) return;
        revision = snapshot.revision;
        onEvent({ kind: "snapshot", ...snapshot });
        for (const key of buffer.keys()) {
          if (key <= revision) buffer.delete(key);
        }
      };

      const drain = () => {
        if (fetching || revision < 0 || revision < neededRevision) return;
        let event = buffer.get(revision + 1);
        while (event) {
          revision = event.revision;
          buffer.delete(revision);
          onEvent(event);
          event = buffer.get(revision + 1);
        }
      };

      const report = (error: unknown) => {
        if (active) onError?.(normalizeIpcError(error));
      };

      const refresh = async () => {
        if (fetching) return;
        fetching = true;
        try {
          const dto = await callIpc("transfer_get_snapshot", () => commands.transferGetSnapshot({ expectedSessionId }));
          if (!active) return;
          const before = revision;
          establish(toSnapshot(dto));
          fetching = false;
          drain();
          if (revision < neededRevision || buffer.size > 0) {
            if (revision > before) void refresh();
            else report({ code: "transfer_sync_failed", messageKey: "transfer.sync_failed", retry: "manual" });
          }
        } catch (error) {
          fetching = false;
          report(error);
        }
      };

      const channel = new Channel<TransferEventDto>((dto) => {
        if (!active) return;
        if (dto.kind === "folders" || dto.kind === "pace" || dto.kind === "folder_scan") {
          const folderEvent = parseUploadFolderStreamEvent(dto);
          if (folderEvent) {
            if (folderEvent.sessionId === expectedSessionId) onEvent(folderEvent);
            return;
          }
          const rawSession = (dto as { sessionId?: unknown }).sessionId;
          if (typeof rawSession === "string" && rawSession !== expectedSessionId) return;
          const now = Date.now();
          if (now - lastMalformedFolderResyncAt >= MALFORMED_FOLDER_RESYNC_MIN_MS) {
            lastMalformedFolderResyncAt = now;
            logUiDiagnostic("warn", "transfer", `malformed folder stream event: kind=${dto.kind}`);
            onEvent({ kind: "resync_required", sessionId: expectedSessionId, revision: Math.max(0, revision) });
          }
          return;
        }
        if (dto.sessionId !== expectedSessionId) return;
        if (dto.kind === "resync_required") {
          onEvent({ kind: "resync_required", sessionId: dto.sessionId, revision: dto.revision });
          if (dto.revision > revision) {
            neededRevision = Math.max(neededRevision, dto.revision);
            drain();
            if (revision < 0 || revision < neededRevision || buffer.size > 0) void refresh();
          }
          return;
        }
        if (dto.revision <= revision) return;
        const event = toEvent(dto);
        if (event.kind === "snapshot") {
          establish(event);
        } else {
          buffer.set(event.revision, event);
          if (buffer.size > 256) {
            neededRevision = Math.max(neededRevision, event.revision);
            buffer.clear();
          }
        }
        drain();
        if (revision < 0 || revision < neededRevision || buffer.size > 0) void refresh();
      });

      void callIpc("transfer_subscribe", () => commands.transferSubscribe({ expectedSessionId }, channel)).catch(report);
      void refresh();

      return () => {
        active = false;
        channel.onmessage = () => {};
        buffer.clear();
      };
    },

    prepareDestination: (input) =>
      callIpc("transfer_pick_directory", () => commands.transferPickDirectory({ ...input, pick: false })).then((result) => {
        if (result.cancelled || !result.destination) {
          throw ipcError("destination_unavailable", "transfer.destination_unavailable", "manual");
        }
        return { ...result.destination, fellBack: Boolean(result.fellBack) };
      }),

    pickDestination: (input) =>
      callIpc("transfer_pick_directory", () => commands.transferPickDirectory({ ...input, pick: true })).then((result) =>
        result.cancelled || !result.destination
          ? { cancelled: true } as const
          : { cancelled: false, destination: result.destination as DestinationDescriptor }),

    enqueueDownload: (input) => callIpc("transfer_enqueue_download", () => commands.transferEnqueueDownload(input)).then((result) => ({
      acceptedTransferIds: result.acceptedTransferIds,
      snapshot: toSnapshot(result.snapshot),
      partialFailures: result.partialFailures,
      skippedExistingCount: result.skippedExistingCount ?? 0,
    })),

    controlTask: ({ action, ...input }) => {
      const pending = (() => {
        switch (action) {
          case "pause": return callIpc("transfer_pause", () => commands.transferPause(input));
          case "resume": return callIpc("transfer_resume", () => commands.transferResume(input));
          case "retry": return callIpc("transfer_retry", () => commands.transferRetry(input));
          case "cancel": return callIpc("transfer_cancel", () => commands.transferCancel(input));
        }
      })();
      return pending.then((result) => ({
        snapshot: toSnapshot(result.snapshot),
        skippedCount: result.skippedCount,
      }));
    },

    removeRecords: (input) => callIpc("transfer_remove", () => commands.transferRemove(input)).then((result) => ({
      snapshot: toSnapshot(result.snapshot),
      missingLocalFileNames: result.missingLocalFileNames,
      failedFileDeletes: result.failedFileDeletes,
    })),

    reveal: (input) => callIpc("transfer_reveal", () => commands.transferReveal(input)),
  };

  return { transferPort, canDownload: hasCapability(capabilities, "transfer.download.enqueue") };
}