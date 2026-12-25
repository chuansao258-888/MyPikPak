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

/** LUP-B10 / F15: only files inside folders count toward the 500-file threshold. */
export function isLargeFolderDrop(candidates: readonly UploadCandidate[]): boolean {
  const folders = candidates.filter((item) => item.kind === "directory");
  if (folders.length === 0) return false;
  if (folders.some((item) => item.scanning)) return true;
  const folderFiles = folders.reduce((sum, item) => sum + item.fileCount, 0);
  return folderFiles > LARGE_DROP_FILE_THRESHOLD;
}

export function mergeUploadCandidates(current: readonly UploadCandidate[], added: readonly UploadCandidate[]) {
  const merged = new Map(current.map((item) => [item.sourceGrantId, item]));
  for (const item of added) {
    if (!merged.has(item.sourceGrantId)) merged.set(item.sourceGrantId, item);
  }
  return [...merged.values()];
}
