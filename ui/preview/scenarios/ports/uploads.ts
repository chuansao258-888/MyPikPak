import {
  EMPTY_UPLOAD_FOLDER_TOTAL,
  EMPTY_UPLOAD_PACE,
  computeFolderTotal,
  type TransferEvent,
  type TransferPort,
  type TransferTask,
  type UploadFolderFailure,
  type UploadFolderFileFilter,
  type UploadFolderFilesPage,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolderTotal,
  type UploadFolders,
  type UploadPace,
} from "../../../src/features/transfers";
import { zhCN } from "../../../src/locales/zh-CN";
import type {
  DropPort, UploadAdmission, UploadCandidate, UploadDragEvent, UploadDroppedEvent, UploadDragPhase, UploadPort,
} from "../../../src/features/uploads";
import type { PreviewPortsOptions } from "./types";

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export type PreviewLupState = NonNullable<PreviewPortsOptions["lupState"]>;

declare global {
  interface Window {
    /** UPL-PR-9 / LUP-U3 test seam: injects the same native drop & scan events the host emits. */
    __mpTestUploadDrop?: (arg:
      | { phase: UploadDragPhase; dropToken?: string }
      | { drop: { count: number; dropToken?: string } }
      | { largeDrop: { folders: number; filesPerFolder?: number; bytesPerFolder?: number; streaming?: boolean; dropToken?: string } }
      | { folderScan: { grantId: string; files: number; bytes: number; done: boolean } }
      | { resync: { revision?: number } }
      | { error: { code: string; dropToken?: string } }) => void;
  }
}

const LONG_SUFFIX = " · 2026 春季外景完整原片高清归档备份素材合集长名称省略号截断演示目录（未裁切原始图集归档副本）";
const MB = 1024 * 1024;

function makeJob(partial: Partial<UploadFolderJob> & Pick<UploadFolderJob, "jobId" | "position" | "name" | "state">): UploadFolderJob {
  return {
    targetFolderId: "fixture-folder-travel",
    targetLabel: "云盘/套图",
    reason: null,
    filesTotal: 800,
    bytesTotal: Math.round(420 * MB),
    filesDone: 0,
    bytesDone: 0,
    filesFailed: 0,
    filesSkipped: 0,
    speedBps: 0,
    sending: partial.state === "running",
    createdAtMs: 1_766_700_000_000 + partial.position * 1000,
    completedAtMs: null,
    ...partial,
  };
}

const MIXED_FILES: TransferTask[] = [
  { transferId: "mixed-file-1", name: "拍摄计划.docx", state: "running", transferredBytes: 3 * MB, speedBytesPerSec: MB },
  { transferId: "mixed-file-2", name: "场地合同.pdf", state: "queued", transferredBytes: 0, speedBytesPerSec: null },
].map((file) => ({
  ...file, state: file.state as TransferTask["state"], sourceEntryId: "", queueKind: "upload", targetFolderId: null,
  category: "doc", totalBytes: 8 * MB, destinationLabel: "根目录", completedAt: null, canDeleteLocalFile: false,
}));

function buildLupSeed(lupState: PreviewLupState | undefined): {
  jobs: UploadFolderJob[];
  pace: UploadPace;
  total: UploadFolderTotal;
  failures: Map<string, UploadFolderFailure[]>;
} {
  const failures = new Map<string, UploadFolderFailure[]>();
  const sampleFailures: UploadFolderFailure[] = [
    { taskId: "fail-1", relativePath: "img_0123.jpg", reason: "missing_after_retry" },
    {
      taskId: "fail-2",
      relativePath: "img_0458_2026_spring_outdoor_studio_raw_export_full_resolution_uncompressed_archive_long_filename_truncation_sample_0001_final_copy.jpg",
      reason: "source_unreadable",
    },
    { taskId: "fail-3", relativePath: "img_0619.jpg", reason: "source_unreadable" },
  ];

  if (!lupState || lupState === "confirm") {
    return { jobs: [], pace: EMPTY_UPLOAD_PACE, total: EMPTY_UPLOAD_FOLDER_TOTAL, failures };
  }

  // TRF-R3/R4: a few folders beside single files, so both kinds fit on one page.
  if (lupState === "mixed") {
    const sizes = { filesTotal: 24, bytesTotal: 180 * MB };
    const jobs = [
      makeJob({ jobId: "mixed-1", position: 1, name: "外景素材", state: "running", ...sizes, filesDone: 9, bytesDone: 66 * MB, speedBps: 4 * MB }),
      makeJob({ jobId: "mixed-2", position: 2, name: "访谈录音", state: "waiting", ...sizes }),
      makeJob({ jobId: "mixed-3", position: 3, name: "分镜草稿", state: "waiting", ...sizes }),
    ];
    return { jobs, pace: EMPTY_UPLOAD_PACE, total: computeFolderTotal(jobs), failures };
  }

  if (lupState === "scale-failures") {
    const midJobId = "lup-scale-fail-0151";
    failures.set(
      midJobId,
      Array.from({ length: 105 }, (_, i) => ({
        taskId: `scale-fail-${i + 1}`,
        relativePath: `img_${String(i + 1).padStart(4, "0")}.jpg`,
        reason: i % 2 === 0 ? "missing_after_retry" : "source_unreadable",
      })),
    );
    const jobs: UploadFolderJob[] = Array.from({ length: 300 }, (_, idx) => {
      const n = String(idx + 1).padStart(4, "0");
      const running = idx === 0;
      const failed = idx >= 1 && idx <= 199;
      const failCount = idx === 150 ? 105 : failed ? 2 : 0;
      return makeJob({
        jobId: `lup-scale-fail-${n}`,
        position: idx + 1,
        name: `示例套图 ${n}`,
        state: running ? "running" : failed ? "done" : "waiting",
        filesTotal: 800,
        bytesTotal: Math.round(420 * MB),
        filesDone: running ? 356 : failed ? 800 - failCount : 0,
        bytesDone: running ? Math.round(187 * MB) : failed ? Math.round(418 * MB) : 0,
        filesFailed: failCount,
        speedBps: running ? Math.round(6.2 * MB) : 0,
        completedAtMs: failed ? 1_766_700_000_000 + idx * 1000 : null,
      });
    });
    return {
      jobs,
      pace: EMPTY_UPLOAD_PACE,
      total: computeFolderTotal(jobs),
      failures,
    };
  }

  if (lupState === "scale") {
    const jobs: UploadFolderJob[] = Array.from({ length: 2000 }, (_, idx) => {
      const n = String(idx + 1).padStart(4, "0");
      const done = idx < 100;
      const running = idx === 100;
      return makeJob({
        jobId: `lup-scale-${n}`,
        position: idx + 1,
        name: `示例套图 ${n}`,
        state: done ? "done" : running ? "running" : "waiting",
        filesTotal: 800,
        bytesTotal: Math.round(420 * MB),
        filesDone: done ? 800 : running ? 356 : 0,
        bytesDone: done ? Math.round(420 * MB) : running ? Math.round(187 * MB) : 0,
        speedBps: running ? Math.round(6.2 * MB) : 0,
        completedAtMs: done ? 1_766_700_000_000 + idx * 1000 : null,
      });
    });
    return {
      jobs,
      pace: EMPTY_UPLOAD_PACE,
      total: { ...computeFolderTotal(jobs), secondsLeft: 22_800 },
      failures,
    };
  }

  // LUP-B37: totals always derive from the real 300-job list, matching core invariants.
  if (lupState === "done") {
    failures.set("lup-job-011", sampleFailures);
    const jobs: UploadFolderJob[] = Array.from({ length: 300 }, (_, idx) => {
      const num = idx + 1;
      const n = String(num).padStart(3, "0");
      const failed = num === 11 ? 3 : 0;
      const name = num === 298 ? `示例套图 ${n}${LONG_SUFFIX}` : `示例套图 ${n}`;
      return makeJob({
        jobId: `lup-job-${n}`,
        position: num,
        name,
        state: "done",
        filesTotal: 800,
        filesDone: 800 - failed,
        filesFailed: failed,
        bytesTotal: Math.round(420 * MB),
        bytesDone: failed > 0 ? Math.round(418.4 * MB) : Math.round(420 * MB),
        completedAtMs: 1_766_700_000_000 + num * 1000,
      });
    });
    return {
      jobs,
      pace: EMPTY_UPLOAD_PACE,
      total: computeFolderTotal(jobs),
      failures,
    };
  }

  if (lupState === "full") {
    // LUP-B37: core's handle_pace_change stops every feedable job on `space` (no waiting rows).
    const jobs: UploadFolderJob[] = Array.from({ length: 300 }, (_, idx) => {
      const num = idx + 1;
      const n = String(num).padStart(3, "0");
      const done = num <= 235;
      const partial = num === 236;
      const name = num === 237 ? `示例套图 ${n}${LONG_SUFFIX}` : `示例套图 ${n}`;
      return makeJob({
        jobId: `lup-job-${n}`,
        position: num,
        name,
        state: done ? "done" : "stopped",
        reason: done ? null : "space",
        filesTotal: 800,
        filesDone: done ? 800 : partial ? 200 : 0,
        bytesTotal: Math.round(420 * MB),
        bytesDone: done ? Math.round(420 * MB) : partial ? Math.round(105 * MB) : 0,
        completedAtMs: done ? 1_766_700_000_000 + num * 1000 : null,
      });
    });
    return {
      jobs,
      pace: { state: "closed", reason: "space", resumesAtMs: null },
      total: computeFolderTotal(jobs),
      failures,
    };
  }

  // running / slowed / offline / failures: 300 real jobs whose counts sum to 9,640 / 240,000.
  failures.set("lup-job-011", sampleFailures);
  const pace: UploadPace = lupState === "slowed"
    ? { state: "closed", reason: "slowed", resumesAtMs: Date.now() + 118_000 }
    : lupState === "offline"
      ? { state: "closed", reason: "network", resumesAtMs: null }
      : EMPTY_UPLOAD_PACE;

  const jobs: UploadFolderJob[] = Array.from({ length: 300 }, (_, idx) => {
    const num = idx + 1;
    const n = String(num).padStart(3, "0");
    const name = num === 13 ? `示例套图 ${n}${LONG_SUFFIX}` : `示例套图 ${n}`;
    if (num <= 10) {
      const files = num <= 9 ? 850 : 837;
      return makeJob({
        jobId: `lup-job-${n}`,
        position: num,
        name,
        state: "done",
        filesTotal: files,
        filesDone: files,
        bytesTotal: Math.round(420 * MB),
        bytesDone: Math.round(420 * MB),
        completedAtMs: 1_766_700_000_000 + num * 1000,
      });
    }
    if (num === 11) {
      return makeJob({
        jobId: "lup-job-011",
        position: 11,
        name,
        state: "done",
        filesTotal: 800,
        filesDone: 797,
        filesFailed: 3,
        bytesTotal: Math.round(418.2 * MB),
        bytesDone: Math.round(416.8 * MB),
        completedAtMs: 1_766_700_011_000,
      });
    }
    if (num === 12) {
      return makeJob({
        jobId: "lup-job-012",
        position: 12,
        name,
        state: "running",
        filesTotal: 790,
        filesDone: 356,
        bytesTotal: Math.round(412.8 * MB),
        bytesDone: Math.round(186.0 * MB),
        speedBps: pace.state === "open" ? Math.round(6.2 * MB) : 0,
      });
    }
    const waitingFiles = num === 13 ? 897 : 798;
    return makeJob({
      jobId: `lup-job-${n}`,
      position: num,
      name,
      state: "waiting",
      filesTotal: waitingFiles,
      filesDone: 0,
      bytesTotal: Math.round(420 * MB),
      bytesDone: 0,
    });
  });

  const computed = computeFolderTotal(jobs);
  return {
    jobs,
    pace,
    total: {
      ...computed,
      secondsLeft: pace.state === "open" ? 22_800 : null,
    },
    failures,
  };
}

function buildLargeFolderCandidates(count: number, filesPerFolder = 800, bytesPerFolder = Math.round(428 * MB), streaming = false): UploadCandidate[] {
  return Array.from({ length: count }, (_, idx) => {
    const n = String(idx + 1).padStart(3, "0");
    const name = idx === 2
      ? `示例套图 ${n} · 2026 春季外景完整原片高清归档备份素材合集长名称演示目录（未裁切原始文件）`
      : `示例套图 ${n}`;
    return {
      sourceGrantId: `lup-grant-${n}`,
      kind: "directory",
      displayName: name,
      relativeDir: "",
      fileCount: streaming ? 0 : filesPerFolder,
      emptyDirectoryCount: 0,
      totalBytes: streaming ? 0 : bytesPerFolder,
      scanning: streaming,
    };
  });
}

export function syntheticUploads(
  downloads: TransferPort,
  accountFor: (id: string) => string,
  recovery: boolean,
  stayActive = false,
  lupState?: PreviewLupState,
): {
  transferPort: TransferPort;
  uploadPort: UploadPort;
  folderJobsPort: UploadFolderJobsPort;
  dropPort: DropPort;
  dropTest: NonNullable<Window["__mpTestUploadDrop"]>;
} {
  let session: string | undefined;
  let revision = 0;
  let sequence = 0;
  let filePicks = 0;
  let downloadTasks: TransferTask[] = [];
  const tasks = new Map<string, TransferTask>();
  const grants = new Map<string, UploadCandidate[]>();
  const requests = new Map<string, UploadAdmission>();
  const subscribers = new Set<(event: TransferEvent) => void>();

  let folderJobs: UploadFolderJob[] = [];
  let folderRevision = 0;
  let uploadPace: UploadPace = EMPTY_UPLOAD_PACE;
  let uploadFolderTotal: UploadFolderTotal = EMPTY_UPLOAD_FOLDER_TOTAL;
  let folderFailures = new Map<string, UploadFolderFailure[]>();

  function resetFolderState() {
    const seeded = buildLupSeed(lupState);
    folderJobs = seeded.jobs.map((job) => ({ ...job }));
    folderRevision = 0;
    uploadPace = { ...seeded.pace };
    uploadFolderTotal = { ...seeded.total };
    folderFailures = seeded.failures;
  }

  function activate(id: string) {
    accountFor(id);
    if (session === id) return;
    session = id;
    revision = 0;
    filePicks = 0;
    downloadTasks = [];
    tasks.clear();
    grants.clear();
    requests.clear();
    if (lupState === "mixed") for (const task of MIXED_FILES) tasks.set(task.transferId, { ...task });
    resetFolderState();
  }
  const snapshot = (sessionId: string) => ({ sessionId, revision, tasks: [...downloadTasks, ...tasks.values()] });
  const emit = (id: string) => {
    revision += 1;
    for (const send of subscribers) send({ kind: "snapshot", ...snapshot(id) });
  };
  const emitFolders = (id: string, changed: UploadFolderJob[], removed: string[] = []) => {
    folderRevision += 1;
    for (const send of subscribers) {
      send({ kind: "folders", sessionId: id, revision: folderRevision, changed, removed, total: uploadFolderTotal });
    }
  };
  const emitPace = (id: string) => {
    folderRevision += 1;
    for (const send of subscribers) send({ kind: "pace", sessionId: id, revision: folderRevision, pace: uploadPace });
  };
  const candidate = (id: string, name: string, size: number): UploadCandidate => ({
    sourceGrantId: id, kind: "file", displayName: name, relativeDir: "", fileCount: 1,
    totalBytes: size, emptyDirectoryCount: 0, scanning: false,
  });

  const folderSnapshot = (): UploadFolders => ({
    revision: folderRevision,
    jobs: folderJobs.map((job) => ({ ...job })),
    pace: { ...uploadPace },
    total: { ...uploadFolderTotal },
  });

  const uploadPort: UploadPort = {
    async pickUploadSources({ mode, expectedSessionId }) {
      activate(expectedSessionId);
      const lc125Conflict = typeof window !== "undefined" && new URLSearchParams(window.location.search).get("lc125Conflict") === "1";
      if (mode === "files" && lc125Conflict) {
        filePicks += 1;
        const name = "海边日记.mp4";
        const file = candidate(`lc125-conflict-${filePicks}`, name, 2048);
        grants.set(file.sourceGrantId, [file]);
        return { cancelled: false, candidates: [file] };
      }
      if (mode === "files" && ++filePicks === 2 && !recovery) return { cancelled: true, candidates: [] };
      if (mode === "folder") {
        if (lupState === "confirm") {
          const large = buildLargeFolderCandidates(300, 800, Math.round(428.032 * MB), false);
          for (const item of large) grants.set(item.sourceGrantId, [item]);
          return { cancelled: false, candidates: large };
        }
        const nested = { ...candidate("preview-folder", "nested.txt", 300), relativeDir: "旅行资料/备份" };
        grants.set(nested.sourceGrantId, [nested]);
        return { cancelled: false, candidates: [{
          ...nested, kind: "directory", displayName: "旅行资料", relativeDir: "", emptyDirectoryCount: 1,
        }] };
      }
      const files = filePicks === 1
        ? [candidate("preview-doc-1", "会议议程.pdf", 880640), candidate("preview-doc-2", "会议议程.pdf", 2400),
          candidate("preview-image", "展位平面图.png", 2_400_000)]
        : [candidate(`preview-doc-${filePicks + 2}`, "会议议程.pdf", 1300)];
      for (const file of files) grants.set(file.sourceGrantId, [file]);
      return { cancelled: false, candidates: files };
    },
    async enqueueUpload({ expectedSessionId, requestId, sourceGrantIds, targetFolderId }) {
      activate(expectedSessionId);
      const replay = requests.get(requestId);
      if (replay) return replay;
      const uniqueIds = [...new Set(sourceGrantIds)];
      const sources = uniqueIds.flatMap((id) => grants.get(id) ?? []);
      const folderSources = sources.filter((item) => item.kind === "directory");
      const folderFiles = folderSources.reduce((sum, item) => sum + item.fileCount, 0);
      const isFolderBatch = folderSources.length > 0
        && (folderFiles > 500 || folderSources.some((item) => item.scanning));

      if (isFolderBatch) {
        const created: UploadFolderJob[] = [];
        const returnedFolders: UploadFolderJob[] = [];
        const admissionItems: UploadAdmission["items"] = [];
        let rejectedCount = 0;
        let hasRunning = folderJobs.some((job) => job.state === "running");

        for (const source of sources) {
          const existing = folderJobs.find(
            (job) => job.state !== "done" && job.name === source.displayName && job.targetFolderId === targetFolderId,
          );
          if (existing) {
            returnedFolders.push(existing);
            admissionItems.push({
              candidate: source,
              uploadId: null,
              errorCode: "folder_job_exists",
              emptyDirectory: false,
            });
            rejectedCount += 1;
            continue;
          }
          const jobState = source.scanning
            ? "counting" as const
            : !hasRunning
              ? "running" as const
              : "waiting" as const;
          if (jobState === "running") hasRunning = true;
          const job = makeJob({
            jobId: `preview-folder-job-${++sequence}`,
            position: folderJobs.length + created.length + 1,
            name: source.displayName,
            targetFolderId,
            targetLabel: targetFolderId ? "云盘/套图" : "云盘/根目录",
            state: jobState,
            filesTotal: source.scanning ? null : source.fileCount,
            bytesTotal: source.scanning ? null : source.totalBytes,
            filesDone: 0,
            bytesDone: 0,
            speedBps: 0,
          });
          created.push(job);
          returnedFolders.push(job);
          // LUP-B37: core puts admitted folder candidates into `items` with uploadId: null, errorCode: null.
          admissionItems.push({
            candidate: source,
            uploadId: null,
            errorCode: null,
            emptyDirectory: false,
          });
        }

        if (created.length > 0) {
          folderJobs = [...folderJobs, ...created];
          uploadFolderTotal = computeFolderTotal(folderJobs);
          emitFolders(expectedSessionId, created);
        }
        const result: UploadAdmission = {
          requestId,
          items: admissionItems,
          folders: returnedFolders,
          acceptedCount: 0,
          rejectedCount,
          expandedFileCount: folderFiles,
          emptyDirectoryCount: 0,
        };
        requests.set(requestId, result);
        return result;
      }

      const items = sources.map((source) => ({
        candidate: source, uploadId: `preview-up-${++sequence}`, errorCode: null, emptyDirectory: false,
      }));
      for (const { uploadId, candidate: source } of items) {
        tasks.set(uploadId, {
          transferId: uploadId, sourceEntryId: "", queueKind: "upload", targetFolderId,
          name: source.displayName, category: "doc", state: "queued", totalBytes: source.totalBytes,
          transferredBytes: 0, speedBytesPerSec: null, destinationLabel: targetFolderId ? "选定文件夹" : "根目录",
          completedAt: null, canDeleteLocalFile: false,
        });
      }
      const result = { requestId, items, acceptedCount: items.length, rejectedCount: 0, expandedFileCount: items.length,
        emptyDirectoryCount: Number(sourceGrantIds.includes("preview-folder")) };
      requests.set(requestId, result);
      emit(expectedSessionId);
      await wait(0);
      if (expectedSessionId === session && stayActive) {
        for (const { uploadId, candidate: source } of items) {
          const task = tasks.get(uploadId);
          if (!task || task.state !== "queued") continue;
          tasks.set(uploadId, { ...task, state: "running", transferredBytes: Math.floor(source.totalBytes * 0.43), speedBytesPerSec: 1_048_576 });
        }
        emit(expectedSessionId);
      }
      if (expectedSessionId === session && !stayActive) {
        for (const { uploadId, candidate: source } of items) {
          const task = tasks.get(uploadId);
          if (!task || task.state !== "queued") continue;
          const code = recovery && uploadId === "preview-up-1" ? "source_changed"
            : recovery && uploadId === "preview-up-2" ? "outcome_unknown" : null;
          tasks.set(uploadId, code ? {
            ...task, state: "failed", error: { code, messageKey: `upload.${code}`,
              retry: code === "outcome_unknown" ? "reconcile" : "none" },
          } : { ...task, state: "completed", transferredBytes: source.totalBytes, completedAt: "2026-11-23T10:00:00Z" });
        }
        emit(expectedSessionId);
      }
      return result;
    },
    async reconcileUpload({ expectedSessionId, uploadId }) {
      activate(expectedSessionId);
      const task = tasks.get(uploadId);
      if (task?.error?.code !== "outcome_unknown") return { outcome: "failed" };
      tasks.set(uploadId, { ...task, state: "completed", transferredBytes: task.totalBytes ?? 0,
        error: undefined, completedAt: "2026-11-23T10:00:00Z" });
      emit(expectedSessionId);
      return { outcome: "confirmed" };
    },
  };

  const folderJobsPort: UploadFolderJobsPort = {
    async getUploadFolders({ expectedSessionId }) {
      activate(expectedSessionId);
      return folderSnapshot();
    },
    async controlUploadFolders({ expectedSessionId, jobIds, action }) {
      activate(expectedSessionId);
      const all = jobIds.length === 0;
      const targetSet = new Set(jobIds);
      const changed: UploadFolderJob[] = [];
      const removed: string[] = [];
      const draining: string[] = [];
      // LUP-B37 / §13: resume/retry_failed reopens every closed gate except `slowed`.
      const reopenedPace = (action === "resume" || action === "retry_failed")
        && uploadPace.state === "closed"
        && uploadPace.reason !== "slowed";
      if (reopenedPace) uploadPace = EMPTY_UPLOAD_PACE;

      if (action === "pause") {
        folderJobs = folderJobs.map((job) => {
          if ((!all && !targetSet.has(job.jobId)) || !["counting", "waiting", "running"].includes(job.state)) return job;
          const next = { ...job, state: "paused" as const, speedBps: 0, sending: false };
          changed.push(next);
          return next;
        });
      } else if (action === "resume") {
        let startedRunning = folderJobs.some((job) => job.state === "running");
        folderJobs = folderJobs.map((job) => {
          if (!all && !targetSet.has(job.jobId)) return job;
          if (job.state !== "paused" && job.state !== "stopped") return job;
          if (job.reason === "target_parent_deleted" || job.reason === "cancelled") return job;
          const nextState = job.filesTotal === null
            ? "counting" as const
            : !startedRunning ? "running" as const : "waiting" as const;
          if (nextState === "running") startedRunning = true;
          const next = {
            ...job,
            state: nextState,
            reason: null,
            // LC-68: a file that starts again has no speed yet.
            speedBps: 0,
            sending: nextState === "running",
          };
          changed.push(next);
          return next;
        });
      } else if (action === "cancel") {
        const kept: UploadFolderJob[] = [];
        for (const job of folderJobs) {
          const match = all ? job.state !== "done" : targetSet.has(job.jobId);
          if (!match) {
            kept.push(job);
          } else if (job.state === "running") {
            // LUP-B37: core moves a running job to stopped(cancelled) while files drain, then removes it.
            const stopped = { ...job, state: "stopped" as const, reason: "cancelled", speedBps: 0, sending: false };
            kept.push(stopped);
            changed.push(stopped);
            draining.push(job.jobId);
          } else {
            folderFailures.delete(job.jobId);
            removed.push(job.jobId);
          }
        }
        folderJobs = kept;
      } else if (action === "remove") {
        const kept: UploadFolderJob[] = [];
        for (const job of folderJobs) {
          const match = all
            ? job.state === "done" && job.filesFailed === 0
            : targetSet.has(job.jobId) && job.state === "done";
          if (match) {
            folderFailures.delete(job.jobId);
            removed.push(job.jobId);
          } else {
            kept.push(job);
          }
        }
        folderJobs = kept;
      } else if (action === "retry_failed") {
        folderJobs = folderJobs.map((job) => {
          if ((!all && !targetSet.has(job.jobId)) || job.filesFailed <= 0) return job;
          if (
            job.reason === "target_parent_deleted"
            || job.reason === "cancelled"
            || job.reason === "target_deleted"
            || job.reason === "folder_too_large"
          ) {
            return job;
          }
          folderFailures.delete(job.jobId);
          const next = { ...job, state: "waiting" as const, filesFailed: 0, reason: null, completedAtMs: null };
          changed.push(next);
          return next;
        });
      }

      uploadFolderTotal = computeFolderTotal(folderJobs, uploadFolderTotal);
      // LUP-B37: core emits `folders` before `pace`.
      if (changed.length > 0 || removed.length > 0) emitFolders(expectedSessionId, changed, removed);
      if (reopenedPace) emitPace(expectedSessionId);
      const result = folderSnapshot();
      if (draining.length > 0) {
        const drainSet = new Set(draining);
        void wait(0).then(() => {
          if (expectedSessionId !== session) return;
          folderJobs = folderJobs.filter((job) => !drainSet.has(job.jobId));
          for (const id of draining) folderFailures.delete(id);
          uploadFolderTotal = computeFolderTotal(folderJobs, uploadFolderTotal);
          emitFolders(expectedSessionId, [], draining);
        });
      }
      return result;
    },
    async listUploadFolderFailures({ expectedSessionId, jobId, cursor }) {
      activate(expectedSessionId);
      const list = folderFailures.get(jobId) ?? [];
      const offset = cursor ? Number.parseInt(cursor, 10) || 0 : 0;
      const page = list.slice(offset, offset + 100);
      const nextOffset = offset + page.length;
      return {
        items: page,
        nextCursor: nextOffset < list.length ? String(nextOffset) : null,
      };
    },
    async listUploadFolderFiles({ expectedSessionId, jobId, filter, offset, limit }): Promise<UploadFolderFilesPage> {
      activate(expectedSessionId);
      const job = folderJobs.find((item) => item.jobId === jobId);
      if (!job) {
        return { sourceReadable: false, total: 0, counts: { sending: 0, waiting: 0, done: 0, failed: 0 }, items: [] };
      }
      const totalFiles = job.filesTotal ?? Math.max(0, job.filesDone + job.filesFailed);
      const failedList = folderFailures.get(jobId) ?? [];
      const failed = job.filesFailed;
      const done = job.filesDone;
      const openRemaining = Math.max(0, totalFiles - done - failed);
      const sending = job.state === "running" && openRemaining > 0 ? Math.min(2, openRemaining) : 0;
      const waiting = Math.max(0, openRemaining - sending);
      const counts = { sending, waiting, done, failed };
      const total = filter === "all" ? sending + waiting + done + failed : counts[filter];
      const safeOffset = Math.max(0, Math.floor(offset));
      const safeLimit = Math.max(1, Math.min(200, Math.floor(limit)));
      const end = Math.min(total, safeOffset + safeLimit);
      const itemAt = (state: Exclude<UploadFolderFileFilter, "all">, localIndex: number): UploadFolderFilesPage["items"][number] => {
        if (state === "sending") {
          const fileNo = done + failed + localIndex + 1;
          const sizeBytes = 2 * MB;
          return {
            path: `RAW/img_${String(fileNo).padStart(4, "0")}.jpg`,
            sizeBytes,
            state: "sending",
            bytesDone: Math.round(sizeBytes * (localIndex === 0 ? 0.62 : 0.25)),
            speedBps: localIndex === 0 ? Math.max(1, Math.round(job.speedBps * 0.65)) : Math.round(job.speedBps * 0.35),
            reason: null,
          };
        }
        if (state === "failed") {
          const recorded = failedList[localIndex];
          return {
            path: recorded?.relativePath ?? `img_${String(localIndex + 1).padStart(4, "0")}.jpg`,
            sizeBytes: Math.round(1.5 * MB),
            state: "failed",
            bytesDone: 0,
            speedBps: 0,
            reason: recorded?.reason ?? "source_unreadable",
          };
        }
        if (state === "waiting") {
          const fileNo = done + failed + sending + localIndex + 1;
          const sub = fileNo % 3 === 0 ? "精选/" : "";
          return {
            path: `${sub}img_${String(fileNo).padStart(4, "0")}.jpg`,
            sizeBytes: Math.round(512 * 1024),
            state: "waiting",
            bytesDone: 0,
            speedBps: 0,
            reason: null,
          };
        }
        const fileNo = Math.max(1, done - localIndex);
        return {
          path: `img_${String(fileNo).padStart(4, "0")}.jpg`,
          sizeBytes: Math.round(512 * 1024),
          state: "done",
          bytesDone: Math.round(512 * 1024),
          speedBps: 0,
          reason: null,
        };
      };
      const items: UploadFolderFilesPage["items"] = [];
      for (let idx = safeOffset; idx < end; idx += 1) {
        if (filter !== "all") {
          items.push(itemAt(filter, idx));
          continue;
        }
        if (idx < sending) items.push(itemAt("sending", idx));
        else if (idx < sending + failed) items.push(itemAt("failed", idx - sending));
        else if (idx < sending + failed + waiting) items.push(itemAt("waiting", idx - sending - failed));
        else items.push(itemAt("done", idx - sending - failed - waiting));
      }
      return { sourceReadable: true, total, counts, items };
    },
  };

  const transferPort: TransferPort = {
    ...downloads,
    async getSnapshot(input) { activate(input.expectedSessionId); return snapshot(input.expectedSessionId); },
    subscribe(input) {
      activate(input.expectedSessionId);
      subscribers.add(input.onEvent);
      input.onEvent({ kind: "snapshot", ...snapshot(input.expectedSessionId) });
      return () => { subscribers.delete(input.onEvent); };
    },
    async enqueueDownload(input) {
      activate(input.expectedSessionId);
      const result = await downloads.enqueueDownload(input);
      activate(input.expectedSessionId);
      downloadTasks = result.snapshot.tasks;
      emit(input.expectedSessionId);
      return { ...result, snapshot: snapshot(input.expectedSessionId) };
    },
    async controlTask(input) {
      activate(input.expectedSessionId);
      if (input.transferIds.every((id) => !id.startsWith("preview-up-"))) {
        const result = await downloads.controlTask(input);
        activate(input.expectedSessionId);
        downloadTasks = result.snapshot.tasks;
        emit(input.expectedSessionId);
        return { ...result, snapshot: snapshot(input.expectedSessionId) };
      }
      let skippedCount = 0;
      for (const id of input.transferIds) {
        const task = tasks.get(id);
        if (!task) { skippedCount++; continue; }
        if (input.action === "cancel" && task.state === "queued") tasks.delete(id);
        else if (input.action === "pause" && task.state === "queued") tasks.set(id, { ...task, state: "paused" });
        else if (input.action === "resume" && task.state === "paused") tasks.set(id, {
          ...task, state: "completed", transferredBytes: task.totalBytes ?? 0, completedAt: "2026-11-23T10:00:00Z",
        });
        else skippedCount++;
      }
      emit(input.expectedSessionId);
      return { skippedCount, snapshot: snapshot(input.expectedSessionId) };
    },
    async removeRecords(input) {
      activate(input.expectedSessionId);
      if (input.transferIds.every((id) => !id.startsWith("preview-up-"))) {
        const result = await downloads.removeRecords(input);
        activate(input.expectedSessionId);
        downloadTasks = result.snapshot.tasks;
        emit(input.expectedSessionId);
        return { ...result, snapshot: snapshot(input.expectedSessionId) };
      }
      for (const id of input.transferIds) tasks.delete(id);
      emit(input.expectedSessionId);
      return { snapshot: snapshot(input.expectedSessionId), failedFileDeletes: [], missingLocalFileNames: [] };
    },
  };
  // TRF-DD01/DD02/LC-134 (preview): a fake drop surface mirroring the host events.
  const dragSubscribers = new Set<(event: UploadDragEvent) => void>();
  const droppedSubscribers = new Set<(event: UploadDroppedEvent) => void>();
  const pendingDrops = new Map<string, UploadCandidate[]>();
  let dropSeq = 0;
  const dropPort: DropPort = {
    subscribeUploadDrag(onEvent) {
      dragSubscribers.add(onEvent);
      return () => { dragSubscribers.delete(onEvent); };
    },
    subscribeUploadDropped(onDropped) {
      droppedSubscribers.add(onDropped);
      return () => { droppedSubscribers.delete(onDropped); };
    },
    async takeDroppedSources({ expectedSessionId, dropId }) {
      activate(expectedSessionId);
      const candidates = pendingDrops.get(dropId) ?? [];
      pendingDrops.delete(dropId);
      return { cancelled: false, candidates };
    },
  };
  // Installed on `window` by PreviewHost's effect (after commit), so the seam
  // always targets the committed ports instance, not a StrictMode-drawn one.
  const dropTest: NonNullable<Window["__mpTestUploadDrop"]> = (arg) => {
    if ("phase" in arg) {
      const event: UploadDragEvent = arg.dropToken
        ? { phase: arg.phase, dropToken: arg.dropToken }
        : { phase: arg.phase };
      for (const send of dragSubscribers) send(event);
      return;
    }
    if ("folderScan" in arg) {
      if (!session) return;
      for (const send of subscribers) {
        send({ kind: "folder_scan", sessionId: session, revision, ...arg.folderScan });
      }
      return;
    }
    if ("resync" in arg) {
      if (!session) return;
      for (const send of subscribers) {
        send({ kind: "resync_required", sessionId: session, revision: arg.resync.revision ?? revision });
      }
      return;
    }
    if ("largeDrop" in arg) {
      dropSeq += 1;
      const dropId = `preview-large-drop-${dropSeq}`;
      const dropToken = arg.largeDrop.dropToken ?? `preview-token-${dropSeq}`;
      const items = buildLargeFolderCandidates(
        arg.largeDrop.folders,
        arg.largeDrop.filesPerFolder ?? 800,
        arg.largeDrop.bytesPerFolder ?? Math.round(428.032 * MB),
        Boolean(arg.largeDrop.streaming),
      );
      for (const item of items) grants.set(item.sourceGrantId, [item]);
      pendingDrops.set(dropId, items);
      if (!arg.largeDrop.dropToken) {
        for (const send of dragSubscribers) send({ phase: "drop", dropToken });
      }
      for (const send of droppedSubscribers) send({ dropId, dropToken });
      return;
    }
    if ("drop" in arg) {
      dropSeq += 1;
      const dropId = `preview-drop-${dropSeq}`;
      const dropToken = arg.drop.dropToken ?? `preview-token-${dropSeq}`;
      const candidates = Array.from({ length: arg.drop.count }, (_, index) => {
        const item = candidate(`preview-drop-${dropSeq}-${index}`, `拖入文件${index + 1}.bin`, 4096);
        grants.set(item.sourceGrantId, [item]);
        return item;
      });
      pendingDrops.set(dropId, candidates);
      // Host order (TRF-DD02/LC-134): emit `drop` with its token first, unless the caller already sent it.
      if (!arg.drop.dropToken) {
        for (const send of dragSubscribers) send({ phase: "drop", dropToken });
      }
      for (const send of droppedSubscribers) send({ dropId, dropToken });
      return;
    }
    dropSeq += 1;
    const dropToken = arg.error.dropToken ?? `preview-token-${dropSeq}`;
    if (!arg.error.dropToken) {
      for (const send of dragSubscribers) send({ phase: "drop", dropToken });
    }
    const error = { code: arg.error.code, messageKey: zhCN.uploads.errorKey(arg.error.code), retry: "none" as const };
    for (const send of droppedSubscribers) send({ dropId: "", dropToken, error });
  };

  return { transferPort, uploadPort, folderJobsPort, dropPort, dropTest };
}
