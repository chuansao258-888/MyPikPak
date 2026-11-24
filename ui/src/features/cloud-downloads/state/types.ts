import type {
  ClipboardMagnet,
  CloudAdmissionItem,
  CloudCreateLineInput,
  CloudLineInput,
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

export interface CloudTorrentInput {
  index: number;
  grantId: string;
}

export interface CloudPort {
  createTarPack?(input: import("../../../domain/cloud").TarPackInput): Promise<import("../../../domain/cloud").TarPackResult>;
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
  subscribe(input: {
    expectedSessionId: string;
    onEvent: (snapshot: CloudSnapshot) => void;
    onError?: (error: CloudPortError) => void;
  }): () => void;
  setPolling(input: { expectedSessionId: string; enabled: boolean }): Promise<{ enabled: boolean }>;
  removeTask(input: { expectedSessionId: string; taskId: string }): Promise<boolean>;
  readClipboardMagnet(input: { expectedSessionId: string }): Promise<ClipboardMagnet | null>;
}


