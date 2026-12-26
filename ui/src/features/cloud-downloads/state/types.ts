import type {
  ClipboardMagnet,
  CloudAdmissionItem,
  CloudCreateLineInput,
  CloudLineInput,
  CloudLinkPreview,
  CloudPage,
  CloudPortError,
  CloudReconcileResult,
  CloudSnapshot,
  LineCheck,
  TorrentPick,
} from "../../../domain/cloud";

export type {
  ClipboardMagnet,
  CloudAdmissionItem,
  CloudCreateLineInput,
  CloudLinkPreview,
  CloudPage,
  CloudPortError,
  CloudReconcileResult,
  CloudSnapshot,
  CloudTarget,
  LineCheck,
  LineStatus,
  PendingSubmission,
  TorrentPick,
} from "../../../domain/cloud";
export { cloudProgress, isCloudTaskActive, isSubmittableLine } from "../../../domain/cloud";
export type { CloudTask, CloudTaskKind, CloudTaskState } from "../../../domain/cloud";

export type CloudTaskFilter = "active" | "completed" | "failed";

export interface CloudTorrentInput {
  index: number;
  grantId: string;
}

export interface CloudPort {
  createTarPack?(input: import("../../../domain/cloud").TarPackInput): Promise<import("../../../domain/cloud").TarPackResult>;
  unpackTar?(input: import("../../../domain/cloud").TarUnpackInput): Promise<import("../../../domain/cloud").TarPackResult>;
  getTarStatus?(input: { operationId: string; expectedSessionId: string }): Promise<import("../../../domain/cloud").TarTaskSnapshot>;
  pickTorrent(input: { expectedSessionId: string }): Promise<TorrentPick>;
  precheck(input: {
    expectedSessionId: string;
    lines: CloudLineInput[];
    torrents: CloudTorrentInput[];
  }): Promise<LineCheck[]>;
  createTasks(input: {
    expectedSessionId: string;
    requestId: string;
    targetFolderId: string | null;
    lines: CloudCreateLineInput[];
  }): Promise<CloudAdmissionItem[]>;
  reconcileSubmission(input: {
    expectedSessionId: string;
    operationId: string;
  }): Promise<CloudReconcileResult>;
  listTasks(input: {
    expectedSessionId: string;
    cursor?: string | null;
  }): Promise<CloudPage>;
  /** STU-B04: persisted first page painted before the silent server refresh. */
  loadSnapshot?(input: { expectedSessionId: string }): Promise<CloudPage | null>;
  subscribe(input: {
    expectedSessionId: string;
    onEvent: (snapshot: CloudSnapshot) => void;
    onError?: (error: CloudPortError) => void;
  }): () => void;
  setPolling(input: { expectedSessionId: string; enabled: boolean }): Promise<{ enabled: boolean }>;
  /** BUB-2c: `deleteFiles` is the「同时删除云盘文件」choice, default false. */
  removeTask(input: {
    expectedSessionId: string;
    taskId: string;
    deleteFiles?: boolean;
  }): Promise<boolean>;
  /** BUB-2d: CLD-07 bulk clear for the tab's phase scope. */
  clearTasks?(input: {
    expectedSessionId: string;
    scope: "active" | "completed" | "all";
    deleteFiles?: boolean;
  }): Promise<{ cleared: number }>;
  readClipboardMagnet(input: { expectedSessionId: string }): Promise<ClipboardMagnet | null>;
  /** CLD-PV-2: one preview per single-link grant, cached in Rust. */
  linkPreview?(input: { expectedSessionId: string; grantId: string }): Promise<CloudLinkPreview>;
}


