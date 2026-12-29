export type DriveCategory = "folder" | "video" | "image" | "audio" | "doc" | "archive" | "other";

export interface DrivePreviewChild {
  id: string;
  category: DriveCategory;
  modifiedAt?: string | null;
}

export interface DriveEntry {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: DriveCategory;
  sizeBytes: number | null;
  modifiedAt: string | null;
  starred: boolean;
  previewChildren?: DrivePreviewChild[];
}

/** `skipped`: an earlier entry ended the run, so this one was not sent (LC-54). */
export type MutationOutcome = "succeeded" | "failed" | "skipped" | "unknown";

export interface BatchItemResult {
  entryId: string;
  name: string;
  outcome: MutationOutcome;
  finalName?: string | null;
  code?: string | null;
  operationId?: string | null;
}

export type ReconcileResult =
  | { status: "resolved"; results: BatchItemResult[] }
  | { status: "unresolved"; results: BatchItemResult[] };

export interface DrivePortError {
  code: string;
  messageKey: string;
  retry: "none" | "manual" | "reconcile";
  operationId?: string;
}

export interface ApplyDefaultPinsOutput {
  changed: boolean;
  pending: boolean;
}

/** An archive opened from a listing. LC-58: `folder` is the open folder, unless that is the root or unknown. */
export interface OpenedArchive {
  id: string;
  name: string;
  folder?: { id: string; name: string };
}
