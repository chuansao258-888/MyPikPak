import type { DrivePortError } from "../../../domain/drive";

export type UploadMode = "files" | "folder";
export type UploadError = DrivePortError;

export interface UploadCandidate {
  sourceGrantId: string;
  kind: "file" | "directory";
  displayName: string;
  relativeDir: string;
  fileCount: number;
  emptyDirectoryCount: number;
  totalBytes: number;
}

export interface UploadAdmission {
  requestId: string;
  items: {
    candidate: UploadCandidate;
    uploadId: string | null;
    errorCode: string | null;
    emptyDirectory: boolean;
  }[];
  acceptedCount: number;
  rejectedCount: number;
  expandedFileCount: number;
  emptyDirectoryCount: number;
}

export interface UploadPort {
  pickUploadSources(input: { expectedSessionId: string; mode: UploadMode }):
    Promise<{ cancelled: boolean; candidates: UploadCandidate[] }>;
  enqueueUpload(input: {
    expectedSessionId: string;
    requestId: string;
    sourceGrantIds: string[];
    targetFolderId: string | null;
  }): Promise<UploadAdmission>;
  reconcileUpload?: (input: { uploadId: string; expectedSessionId: string }) =>
    Promise<{ outcome: "confirmed" | "unknown" | "failed" }>;
}

export interface UploadTarget {
  id: string | null;
  name: string;
}

export function mergeUploadCandidates(current: readonly UploadCandidate[], added: readonly UploadCandidate[]) {
  const merged = new Map(current.map((item) => [item.sourceGrantId, item]));
  for (const item of added) {
    if (!merged.has(item.sourceGrantId)) merged.set(item.sourceGrantId, item);
  }
  return [...merged.values()];
}
