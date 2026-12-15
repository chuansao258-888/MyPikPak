import { Channel } from "@tauri-apps/api/core";
import type {
  CloudAdmissionItem,
  CloudPage,
  CloudPort,
  CloudSnapshot,
  CloudTask,
  LineCheck,
  LineStatus,
  TorrentPick,
} from "../features/cloud-downloads";
import { callIpc, hasCapability, normalizeIpcError } from "./client";
import {
  commands,
  type CapabilitySnapshotDto,
  type CloudSnapshotDto_Deserialize as CloudSnapshotDto,
  type CloudTaskDto_Deserialize as CloudTaskDto,
  type LineCheckDto_Deserialize as LineCheckDto,
} from "./generated/bindings";

const LINE_STATUSES: readonly LineStatus[] = [
  "valid_url", "valid_magnet", "torrent_path", "empty", "duplicate", "invalid_format", "unsupported",
];

function toTask(dto: CloudTaskDto): CloudTask {
  return {
    taskId: dto.taskId,
    kind: dto.kind,
    state: dto.state,
    fileName: dto.fileName,
    sizeBytes: dto.sizeBytes ?? null,
    progressPermille: dto.progressPermille,
    errorCode: dto.errorCode ?? null,
  };
}

function toSnapshot(dto: CloudSnapshotDto): CloudSnapshot {
  return {
    sessionId: dto.sessionId,
    revision: dto.revision,
    polling: dto.polling,
    unavailable: dto.unavailable,
    active: dto.active.map(toTask),
    unresolved: dto.unresolved.map(toTask),
    completedCount: dto.completedCount,
    failedCount: dto.failedCount,
    transferredBytes: dto.transferredBytes,
    totalBytes: dto.totalBytes,
    tarTasks: (dto as CloudSnapshotDto & { tarTasks?: { operationId: string; state: "pending" | "running" | "confirmed" | "failed" | "outcome_unknown"; fileName?: string | null; originLabel?: string | null; errorCode?: string | null }[] }).tarTasks?.map((task) => ({ operationId: task.operationId, state: task.state, fileName: task.fileName ?? null, originLabel: task.originLabel ?? null, errorCode: task.errorCode ?? null })) ?? [],
  };
}

function toLineCheck(dto: LineCheckDto): LineCheck | null {
  if (!LINE_STATUSES.includes(dto.status)) return null;
  return {
    index: dto.index,
    status: dto.status,
    kind: dto.kind ?? null,
    displayHint: dto.displayHint,
  };
}

function toPage(dto: {
  tasks: CloudTaskDto[];
  nextCursor: string | null;
  pending: { operationId: string; lineIndex: number }[];
}): CloudPage {
  return {
    tasks: dto.tasks.map(toTask),
    nextCursor: dto.nextCursor,
    pending: dto.pending,
  };
}

export interface CloudAdapter {
  cloudPort?: CloudPort;
  canCreateCloud: boolean;
  canListCloud: boolean;
  canReconcileCloud: boolean;
  canRemoveCloud: boolean;
  canCreateTar: boolean;
  canReadTar: boolean;
  tarNameManagedByServer: boolean;
}

export function createCloudAdapter(capabilities: CapabilitySnapshotDto): CloudAdapter {
  const canCreateCloud = hasCapability(capabilities, "cloud.task.create");
  const canListCloud = hasCapability(capabilities, "cloud.task.list");
  const canReconcileCloud = hasCapability(capabilities, "cloud.task.status");
  const canRemoveCloud = hasCapability(capabilities, "cloud.task.remove");
  const canCreateTar = hasCapability(capabilities, "cloud.tar.create");
  const canReadTar = hasCapability(capabilities, "cloud.tar.status");
  if (!canCreateCloud && !canListCloud) {
    return { canCreateCloud, canListCloud, canReconcileCloud, canRemoveCloud, canCreateTar, canReadTar, tarNameManagedByServer: canCreateTar };
  }

  const cloudPort: CloudPort = {
    pickTorrent: (input) => callIpc(() => commands.cloudPickTorrent(input)).then(
      (dto): TorrentPick => ({
        cancelled: dto.cancelled,
        grantId: dto.grantId ?? null,
        displayName: dto.displayName ?? null,
      }),
    ),

    precheck: (input) => callIpc(() => commands.cloudPrecheckLinks(input)).then((items) => {
      const checks: LineCheck[] = [];
      for (const dto of items) {
        const check = toLineCheck(dto);
        if (!check) throw { code: "cloud_invalid_response", messageKey: "ipc.invalid_response", retry: "manual" };
        checks.push(check);
      }
      return checks;
    }),

    createTasks: (input) => callIpc(() => commands.cloudCreateTasks(input)).then(
      (items): CloudAdmissionItem[] => items.map((item) => ({
        index: item.index,
        operationId: item.operationId,
        taskId: item.taskId ?? null,
        errorCode: item.errorCode ?? null,
        outcome: item.outcome,
        fileName: item.fileName ?? null,
        fileSize: item.fileSize ?? null,
        thumbnailPreviewUrl: item.thumbnailPreviewUrl ?? null,
      })),
    ),
    createTarPack: canCreateTar ? (input) => callIpc(() => commands.cloudCreateTarPack(input)).then((dto) => ({ operationId: dto.operationId, state: dto.state, replayed: dto.replayed, errorCode: dto.errorCode ?? null })) : undefined,
    getTarStatus: canReadTar ? (input) => callIpc(() => commands.cloudGetTarStatus(input)).then((dto) => ({ operationId: dto.operationId, state: dto.state, fileName: dto.fileName ?? null, originLabel: dto.originLabel ?? null, errorCode: dto.errorCode ?? null })) : undefined,

    reconcileSubmission: (input) => callIpc(() => commands.cloudReconcileSubmission(input)).then(
      (dto) => ({
        operationId: dto.operationId,
        outcome: dto.outcome,
        taskId: dto.taskId ?? null,
      }),
    ),

    listTasks: (input) => callIpc(() => commands.cloudListTasks(input)).then(toPage),
    loadSnapshot: canListCloud
      ? (input) => callIpc(() => commands.cloudTasksSnapshot({ expectedSessionId: input.expectedSessionId })).then(
          (dto) => (dto ? toPage(dto) : null),
        )
      : undefined,

    subscribe({ expectedSessionId, onEvent, onError }) {
      let active = true;
      let revision = -1;
      const channel = new Channel<CloudSnapshotDto>((dto) => {
        if (!active || dto.sessionId !== expectedSessionId || dto.revision <= revision) return;
        revision = dto.revision;
        onEvent(toSnapshot(dto));
      });
      void callIpc(() => commands.cloudSubscribe({ expectedSessionId }, channel)).catch((error: unknown) => {
        if (active) onError?.(normalizeIpcError(error));
      });
      return () => {
        active = false;
        channel.onmessage = () => {};
      };
    },

    setPolling: (input) => callIpc(() => commands.cloudSetPolling(input)),
    removeTask: (input) => callIpc(() => commands.cloudRemoveTask({
      expectedSessionId: input.expectedSessionId,
      taskId: input.taskId,
      deleteFiles: input.deleteFiles ?? false,
    })).then((dto) => dto.removed),
    clearTasks: canRemoveCloud ? (input) => callIpc(() => commands.cloudClearTasks({
      expectedSessionId: input.expectedSessionId,
      scope: input.scope,
      deleteFiles: input.deleteFiles ?? false,
    })).then((dto) => ({ cleared: dto.cleared })) : undefined,
    readClipboardMagnet: (input) => callIpc(() => commands.cloudReadClipboardMagnet(input)).then(
      (dto) => dto.found && dto.grantId
        ? { grantId: dto.grantId, displayHint: dto.displayHint ?? "" }
        : null,
    ),
    linkPreview: (input) => callIpc(() => commands.cloudLinkPreview(input)).then((dto) => ({
      preview: dto.preview
        ? {
            name: dto.preview.name ?? null,
            size: dto.preview.size ?? null,
            fileCount: dto.preview.fileCount ?? null,
            isFolder: dto.preview.isFolder,
            coverDataUrl: dto.preview.coverDataUrl ?? null,
          }
        : null,
      resourceStatus: dto.resourceStatus,
    })),
  };

  return { cloudPort, canCreateCloud, canListCloud, canReconcileCloud, canRemoveCloud, canCreateTar, canReadTar, tarNameManagedByServer: canCreateTar };
}
