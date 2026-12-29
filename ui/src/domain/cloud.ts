import type { DrivePortError } from "./drive";

export type CloudPortError = DrivePortError;

export type CloudTaskKind = "url" | "magnet" | "torrent";

export type CloudTaskState =
  | "queued"
  | "running"
  | "paused"
  | "completed"
  | "failed"
  | "removed"
  | "outcome_unknown";

export interface CloudTask {
  taskId: string;
  kind: CloudTaskKind;
  state: CloudTaskState;
  fileName: string;
  sizeBytes: number | null;
  progressPermille: number;
  errorCode: string | null;
  /** UI-64: when it ended; only a `finished` task of a snapshot has it. */
  completedAt?: string | null;
}

export function isCloudTaskActive(state: CloudTaskState): boolean {
  return state === "queued" || state === "running" || state === "paused";
}

export function cloudProgress(task: CloudTask): number {
  return Math.min(1, Math.max(0, task.progressPermille / 1000));
}

export type LineStatus =
  | "valid_url"
  | "valid_magnet"
  | "torrent_path"
  | "empty"
  | "duplicate"
  | "invalid_format"
  | "unsupported";

export interface CloudLineInput {
  index: number;
  text: string;
}

export interface LineCheck {
  index: number;
  status: LineStatus;
  kind: CloudTaskKind | null;
  displayHint: string;
  /** SPC-B05: the size the link itself states, else null. */
  sizeBytes: number | null;
}

export function isSubmittableLine(status: LineStatus): boolean {
  return status === "valid_url" || status === "valid_magnet" || status === "torrent_path";
}

export interface TorrentPick {
  cancelled: boolean;
  grantId: string | null;
  displayName: string | null;
}

export interface ClipboardMagnet {
  grantId: string;
  displayHint: string;
  /** CLD-LINK-R3: magnet keeps its kind, ed2k/thunder/ftp submit as `url`. */
  kind?: "magnet" | "url";
}

export interface CloudCreateLineInput {
  index: number;
  kind: CloudTaskKind;
  text?: string;
  grantId?: string;
  operationId: string;
}

export type CloudAdmissionOutcome = "confirmed" | "failed" | "outcome_unknown";

export interface CloudAdmissionItem {
  index: number;
  operationId: string;
  taskId: string | null;
  errorCode: string | null;
  outcome: CloudAdmissionOutcome;
  /** CLIP-3b: the preview the CLD-01 reply carried, absent when it did not. */
  fileName?: string | null;
  fileSize?: number | null;
  /** CLIP-3b: a window-scoped `mypikpak-thumb://` handle, never a remote URL. */
  thumbnailPreviewUrl?: string | null;
}

/** CLD-PV-3: CLD-09's pre-submit verdict; `unknown` never blocks. */
export type CloudResourceStatus = "ok" | "limited" | "error" | "unknown";

/** CLD-PV-2: sanitized third-party preview; the cover is a local `data:` URL. */
export interface CloudLinkPreviewItem {
  name: string | null;
  size: number | null;
  fileCount: number | null;
  isFolder: boolean;
  coverDataUrl: string | null;
}

export interface CloudLinkPreview {
  preview: CloudLinkPreviewItem | null;
  resourceStatus: CloudResourceStatus;
}

export type CloudReconcileOutcome = "confirmed" | "failed" | "unknown";

export interface CloudReconcileResult {
  operationId: string;
  outcome: CloudReconcileOutcome;
  taskId: string | null;
}

export interface PendingSubmission {
  operationId: string;
  lineIndex: number;
}

export interface CloudPage {
  tasks: CloudTask[];
  nextCursor: string | null;
  pending: PendingSubmission[];
}

export interface CloudSnapshot {
  sessionId: string;
  revision: number;
  polling: boolean;
  unavailable: boolean;
  active: CloudTask[];
  unresolved: CloudTask[];
  /** Tasks that ended while this session watched them, newest first. */
  finished?: CloudTask[];
  completedCount: number;
  failedCount: number;
  transferredBytes: number;
  totalBytes: number;
  tarTasks?: TarTaskSnapshot[];
}

export interface TarPackInput { entryIds: string[]; originFolderId: string | null; fileName: string; expectedSessionId: string; requestId: string; }
/** LC-56: the server names the folder. */
export type TarUnpackInput = Omit<TarPackInput, "fileName">;
/** LC-54: `convertedIds` are done, `stoppedId` ended the run, and every other entry was not sent. */
export interface TarPackResult {
  operationId: string;
  state: TarTaskState;
  replayed: boolean;
  errorCode: string | null;
  convertedIds: string[];
  stoppedId: string | null;
}

const TAR_SUFFIX = /\.tar$/i;
export const isTarName = (name: string): boolean => TAR_SUFFIX.test(name);
export const withoutTarSuffix = (name: string): string => name.replace(TAR_SUFFIX, "");

export type TarTaskState = "pending" | "running" | "confirmed" | "failed" | "outcome_unknown";
export interface TarTaskSnapshot { operationId: string; state: TarTaskState; fileName: string | null; originLabel: string | null; errorCode: string | null; }

export interface CloudTarget {
  id: string | null;
  name: string;
}

export interface ArchiveEntry {
  path: string;
  isDirectory: boolean;
  sizeBytes: number;
  modifiedAt: string | null;
}

export interface ArchivePage {
  archiveName: string;
  encrypted: boolean;
  passwordRequired: boolean;
  usesDefaultDestination: boolean;
  entries: ArchiveEntry[];
  nextCursor: string | null;
}

export type ArchiveExtractState =
  | "extracting"
  | "completed"
  | "failed"
  | "failed_wrong_password"
  | "failed_corrupted"
  | "outcome_unknown";

export interface ExtractStartResult {
  operationId: string;
  extractId: string | null;
  state: ArchiveExtractState;
}

export interface ExtractStatus {
  state: ArchiveExtractState;
  completedCount: number;
  totalCount: number;
  extractId: string | null;
  resultFolderId?: string | null;
  /** SPC-B02: the quota refusal that ended the task, else null. */
  errorCode?: string | null;
  /** LC-131: ARC-03 wire progress (0..=100); null/absent on the chain route. */
  progress?: number | null;
}

export function archiveEntryName(path: string): string {
  const segments = path.split("/");
  return segments.at(-1) || path;
}

export function archiveEntryDepth(path: string): number {
  return path.split("/").length - 1;
}

export function isZipFileName(name: string): boolean {
  return name.toLowerCase().endsWith(".zip");
}
