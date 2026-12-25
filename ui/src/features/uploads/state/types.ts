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
  /** LUP-B10: true while background `folder_scan` counts are still streaming in. */
  scanning?: boolean;
}

export interface UploadAdmission<TFolder = unknown> {
  requestId: string;
  items: {
    candidate: UploadCandidate;
    uploadId: string | null;
    errorCode: string | null;
    emptyDirectory: boolean;
  }[];
  /** Section 9: folder jobs created for a large drop or pick (typed in transfers/state/folderJobs.ts). */
  folders?: TFolder[];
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

export const LARGE_DROP_FILE_THRESHOLD = 500;

/** LUP-B10: a drop with folders holding more than 500 files together opens 「确认上传」. */
export function isLargeFolderDrop(candidates: readonly UploadCandidate[]): boolean {
  const hasFolder = candidates.some((item) => item.kind === "directory");
  if (!hasFolder) return false;
  if (candidates.some((item) => item.scanning)) return true;
  const totalFiles = candidates.reduce((sum, item) => sum + item.fileCount, 0);
  return totalFiles > LARGE_DROP_FILE_THRESHOLD;
}

export function mergeUploadCandidates(current: readonly UploadCandidate[], added: readonly UploadCandidate[]) {
  const merged = new Map(current.map((item) => [item.sourceGrantId, item]));
  for (const item of added) {
    if (!merged.has(item.sourceGrantId)) merged.set(item.sourceGrantId, item);
  }
  return [...merged.values()];
}
