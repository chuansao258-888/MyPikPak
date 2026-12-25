import type { TransferEvent, TransferFilter } from "./types";

// Section 9 wire contract (docs/plans/large-uploads.md, lane U3).
// Hand-written until the parallel Rust lane lands and regenerates bindings.ts.

export type UploadFolderJobState =
  | "counting"
  | "waiting"
  | "running"
  | "paused"
  | "stopped"
  | "done";

export interface UploadFolderJob {
  jobId: string;
  position: number;
  name: string;
  targetFolderId: string | null;
  targetLabel: string;
  state: UploadFolderJobState;
  reason: string | null;
  filesTotal: number | null;
  bytesTotal: number | null;
  filesDone: number;
  bytesDone: number;
  filesFailed: number;
  filesSkipped: number;
  speedBps: number;
  createdAtMs: number;
  completedAtMs: number | null;
}

export type UploadPaceState = "open" | "closed";
export type UploadPaceReason = "slowed" | "network" | "space" | "traffic" | "daily";

export interface UploadPace {
  state: UploadPaceState;
  reason: UploadPaceReason | null;
  resumesAtMs: number | null;
}

export interface UploadFolderTotal {
  foldersTotal: number;
  foldersDone: number;
  filesTotal: number | null;
  filesDone: number;
  filesFailed: number;
  bytesTotal: number | null;
  bytesDone: number;
  speedBps: number;
  secondsLeft: number | null;
}

export interface UploadFolders {
  jobs: UploadFolderJob[];
  pace: UploadPace;
  total: UploadFolderTotal;
}

export interface UploadFolderFailure {
  taskId: string;
  relativePath: string;
  reason: string;
}

export interface UploadFolderFailuresPage {
  items: UploadFolderFailure[];
  nextCursor: string | null;
}

export type UploadFolderControlAction =
  | "pause"
  | "resume"
  | "cancel"
  | "retry_failed"
  | "remove";

export interface UploadFoldersChangedEvent {
  kind: "folders";
  sessionId: string;
  revision?: number;
  changed: UploadFolderJob[];
  removed: string[];
  total: UploadFolderTotal;
}

export interface UploadPaceEvent {
  kind: "pace";
  sessionId: string;
  revision?: number;
  pace: UploadPace;
}

export interface UploadFolderScanEvent {
  kind: "folder_scan";
  sessionId: string;
  revision?: number;
  grantId: string;
  files: number;
  bytes: number;
  done: boolean;
}

export type UploadFolderStreamEvent =
  | UploadFoldersChangedEvent
  | UploadPaceEvent
  | UploadFolderScanEvent;

export interface UploadFolderJobsPort {
  getUploadFolders(input: { expectedSessionId: string }): Promise<UploadFolders>;
  controlUploadFolders(input: {
    expectedSessionId: string;
    jobIds: string[];
    action: UploadFolderControlAction;
  }): Promise<UploadFolders | null>;
  listUploadFolderFailures(input: {
    expectedSessionId: string;
    jobId: string;
    cursor: string | null;
  }): Promise<UploadFolderFailuresPage>;
}

export const EMPTY_UPLOAD_PACE: UploadPace = {
  state: "open",
  reason: null,
  resumesAtMs: null,
};

export const EMPTY_UPLOAD_FOLDER_TOTAL: UploadFolderTotal = {
  foldersTotal: 0,
  foldersDone: 0,
  filesTotal: 0,
  filesDone: 0,
  filesFailed: 0,
  bytesTotal: 0,
  bytesDone: 0,
  speedBps: 0,
  secondsLeft: null,
};

export const FOLDER_ROW_PREFIX = "folder:";

export function folderRowId(jobId: string): string {
  return `${FOLDER_ROW_PREFIX}${jobId}`;
}

export function jobIdFromRowId(rowId: string): string | null {
  return rowId.startsWith(FOLDER_ROW_PREFIX) ? rowId.slice(FOLDER_ROW_PREFIX.length) : null;
}

const VALID_JOB_STATES = new Set<UploadFolderJobState>([
  "counting", "waiting", "running", "paused", "stopped", "done",
]);

const VALID_PACE_REASONS = new Set<UploadPaceReason>([
  "slowed", "network", "space", "traffic", "daily",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isNonNegativeInt(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function isNullableNonNegativeInt(value: unknown): value is number | null {
  return value === null || value === undefined || isNonNegativeInt(value);
}

function isNullableString(value: unknown): value is string | null {
  return value === null || value === undefined || typeof value === "string";
}

export function parseUploadFolderJob(raw: unknown): UploadFolderJob | null {
  if (!isRecord(raw)) return null;
  if (
    typeof raw.jobId !== "string" || raw.jobId.trim().length === 0 ||
    !isNonNegativeInt(raw.position) ||
    typeof raw.name !== "string" ||
    !isNullableString(raw.targetFolderId) ||
    typeof raw.targetLabel !== "string" ||
    typeof raw.state !== "string" || !VALID_JOB_STATES.has(raw.state as UploadFolderJobState) ||
    !isNullableString(raw.reason) ||
    !isNullableNonNegativeInt(raw.filesTotal) ||
    !isNullableNonNegativeInt(raw.bytesTotal) ||
    !isNonNegativeInt(raw.filesDone) ||
    !isNonNegativeInt(raw.bytesDone) ||
    !isNonNegativeInt(raw.filesFailed) ||
    !isNonNegativeInt(raw.filesSkipped) ||
    !isNonNegativeInt(raw.speedBps) ||
    !isNonNegativeInt(raw.createdAtMs) ||
    !isNullableNonNegativeInt(raw.completedAtMs)
  ) {
    return null;
  }
  return {
    jobId: raw.jobId,
    position: raw.position,
    name: raw.name,
    targetFolderId: raw.targetFolderId ?? null,
    targetLabel: raw.targetLabel,
    state: raw.state as UploadFolderJobState,
    reason: raw.reason ?? null,
    filesTotal: raw.filesTotal ?? null,
    bytesTotal: raw.bytesTotal ?? null,
    filesDone: raw.filesDone,
    bytesDone: raw.bytesDone,
    filesFailed: raw.filesFailed,
    filesSkipped: raw.filesSkipped,
    speedBps: raw.speedBps,
    createdAtMs: raw.createdAtMs,
    completedAtMs: raw.completedAtMs ?? null,
  };
}

export function parseUploadPace(raw: unknown): UploadPace | null {
  if (!isRecord(raw)) return null;
  if (raw.state !== "open" && raw.state !== "closed") return null;
  if (
    raw.reason !== null && raw.reason !== undefined &&
    (typeof raw.reason !== "string" || !VALID_PACE_REASONS.has(raw.reason as UploadPaceReason))
  ) {
    return null;
  }
  if (!isNullableNonNegativeInt(raw.resumesAtMs)) return null;
  return {
    state: raw.state,
    reason: (raw.reason ?? null) as UploadPaceReason | null,
    resumesAtMs: raw.resumesAtMs ?? null,
  };
}

export function parseUploadFolderTotal(raw: unknown): UploadFolderTotal | null {
  if (!isRecord(raw)) return null;
  if (
    !isNonNegativeInt(raw.foldersTotal) ||
    !isNonNegativeInt(raw.foldersDone) ||
    !isNullableNonNegativeInt(raw.filesTotal) ||
    !isNonNegativeInt(raw.filesDone) ||
    !isNonNegativeInt(raw.filesFailed) ||
    !isNullableNonNegativeInt(raw.bytesTotal) ||
    !isNonNegativeInt(raw.bytesDone) ||
    !isNonNegativeInt(raw.speedBps) ||
    !isNullableNonNegativeInt(raw.secondsLeft)
  ) {
    return null;
  }
  return {
    foldersTotal: raw.foldersTotal,
    foldersDone: raw.foldersDone,
    filesTotal: raw.filesTotal ?? null,
    filesDone: raw.filesDone,
    filesFailed: raw.filesFailed,
    bytesTotal: raw.bytesTotal ?? null,
    bytesDone: raw.bytesDone,
    speedBps: raw.speedBps,
    secondsLeft: raw.secondsLeft ?? null,
  };
}

export function parseUploadFolders(raw: unknown): UploadFolders | null {
  if (!isRecord(raw) || !Array.isArray(raw.jobs)) return null;
  const pace = parseUploadPace(raw.pace);
  const total = parseUploadFolderTotal(raw.total);
  if (!pace || !total) return null;
  const jobs: UploadFolderJob[] = [];
  const seen = new Set<string>();
  for (const item of raw.jobs) {
    const job = parseUploadFolderJob(item);
    if (!job || seen.has(job.jobId)) return null;
    seen.add(job.jobId);
    jobs.push(job);
  }
  return { jobs, pace, total };
}

export function parseUploadFolderFailure(raw: unknown): UploadFolderFailure | null {
  if (!isRecord(raw)) return null;
  if (
    typeof raw.taskId !== "string" || raw.taskId.trim().length === 0 ||
    typeof raw.relativePath !== "string" ||
    typeof raw.reason !== "string"
  ) {
    return null;
  }
  return {
    taskId: raw.taskId,
    relativePath: raw.relativePath,
    reason: raw.reason,
  };
}

export function parseUploadFolderFailuresPage(raw: unknown): UploadFolderFailuresPage | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) return null;
  if (!isNullableString(raw.nextCursor)) return null;
  const items: UploadFolderFailure[] = [];
  for (const item of raw.items) {
    const parsed = parseUploadFolderFailure(item);
    if (!parsed) return null;
    items.push(parsed);
  }
  return { items, nextCursor: raw.nextCursor ?? null };
}

export function parseUploadFolderStreamEvent(raw: unknown): UploadFolderStreamEvent | null {
  if (!isRecord(raw) || typeof raw.sessionId !== "string") return null;
  const revision = isNonNegativeInt(raw.revision) ? raw.revision : undefined;
  if (raw.kind === "folders") {
    if (!Array.isArray(raw.changed) || !Array.isArray(raw.removed)) return null;
    const total = parseUploadFolderTotal(raw.total);
    if (!total) return null;
    const changed: UploadFolderJob[] = [];
    for (const item of raw.changed) {
      const job = parseUploadFolderJob(item);
      if (!job) return null;
      changed.push(job);
    }
    const removed: string[] = [];
    for (const id of raw.removed) {
      if (typeof id !== "string" || id.trim().length === 0) return null;
      removed.push(id);
    }
    return {
      kind: "folders",
      sessionId: raw.sessionId,
      ...(revision !== undefined ? { revision } : {}),
      changed,
      removed,
      total,
    };
  }
  if (raw.kind === "pace") {
    const pace = parseUploadPace(isRecord(raw.pace) ? raw.pace : raw);
    if (!pace) return null;
    return {
      kind: "pace",
      sessionId: raw.sessionId,
      ...(revision !== undefined ? { revision } : {}),
      pace,
    };
  }
  if (raw.kind === "folder_scan") {
    if (
      typeof raw.grantId !== "string" || raw.grantId.trim().length === 0 ||
      !isNonNegativeInt(raw.files) ||
      !isNonNegativeInt(raw.bytes) ||
      typeof raw.done !== "boolean"
    ) {
      return null;
    }
    return {
      kind: "folder_scan",
      sessionId: raw.sessionId,
      ...(revision !== undefined ? { revision } : {}),
      grantId: raw.grantId,
      files: raw.files,
      bytes: raw.bytes,
      done: raw.done,
    };
  }
  return null;
}

export function isFolderStreamEvent(event: TransferEvent): event is UploadFolderStreamEvent {
  return event.kind === "folders" || event.kind === "pace" || event.kind === "folder_scan";
}

export function sortFolderJobs(jobs: readonly UploadFolderJob[]): UploadFolderJob[] {
  return [...jobs].sort((a, b) => a.position - b.position || a.createdAtMs - b.createdAtMs);
}

export function mergeFolderJobs(
  current: readonly UploadFolderJob[],
  changed: readonly UploadFolderJob[],
  removed: readonly string[],
): UploadFolderJob[] {
  const byId = new Map(current.map((job) => [job.jobId, job] as const));
  for (const id of removed) byId.delete(id);
  for (const job of changed) byId.set(job.jobId, job);
  return sortFolderJobs([...byId.values()]);
}

export function computeFolderTotal(
  jobs: readonly UploadFolderJob[],
  fallback?: UploadFolderTotal | null,
): UploadFolderTotal {
  if (jobs.length === 0) return EMPTY_UPLOAD_FOLDER_TOTAL;
  let foldersDone = 0;
  let filesTotal: number | null = 0;
  let bytesTotal: number | null = 0;
  let filesDone = 0;
  let bytesDone = 0;
  let filesFailed = 0;
  let speedBps = 0;
  for (const job of jobs) {
    if (job.state === "done") foldersDone += 1;
    if (job.filesTotal === null) filesTotal = null;
    else if (filesTotal !== null) filesTotal += job.filesTotal;
    if (job.bytesTotal === null) bytesTotal = null;
    else if (bytesTotal !== null) bytesTotal += job.bytesTotal;
    filesDone += job.filesDone;
    bytesDone += job.bytesDone;
    filesFailed += job.filesFailed;
    if (job.state === "running") speedBps += job.speedBps;
  }
  return {
    foldersTotal: jobs.length,
    foldersDone,
    filesTotal,
    filesDone,
    filesFailed,
    bytesTotal,
    bytesDone,
    speedBps,
    secondsLeft: speedBps > 0 ? (fallback?.secondsLeft ?? null) : null,
  };
}

export function isFolderJobActive(job: Pick<UploadFolderJob, "state">): boolean {
  return job.state === "counting" || job.state === "waiting" || job.state === "running";
}

export function isFolderJobHardStopped(pace: UploadPace): boolean {
  return pace.state === "closed" && (pace.reason === "space" || pace.reason === "traffic");
}

/** Decided rule: 「全部暂停」 stays visible in every state in which something could still be sent. */
export function canStillSendFolderJobs(
  jobs: readonly UploadFolderJob[],
  pace: UploadPace,
): boolean {
  if (isFolderJobHardStopped(pace)) return false;
  return jobs.some((job) => isFolderJobActive(job));
}

export function isFolderJobFailed(job: Pick<UploadFolderJob, "state" | "filesFailed" | "reason">): boolean {
  if (job.filesFailed > 0) return true;
  if (job.state === "stopped" && job.reason !== null && job.reason !== "space" && job.reason !== "traffic" && job.reason !== "daily") {
    return true;
  }
  return false;
}

export function matchesFolderJobFilter(job: UploadFolderJob, filter: TransferFilter): boolean {
  if (filter === "all") return true;
  if (filter === "completed") return job.state === "done" && job.filesFailed === 0;
  if (filter === "failed") return isFolderJobFailed(job);
  return job.state !== "done";
}

export function visibleFolderJobs(
  jobs: readonly UploadFolderJob[],
  filter: TransferFilter,
  removingIds?: ReadonlyMap<string, number>,
): UploadFolderJob[] {
  return jobs.filter((job) => !removingIds?.has(job.jobId) && matchesFolderJobFilter(job, filter));
}
