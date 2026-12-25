import {
  EMPTY_UPLOAD_FOLDER_TOTAL,
  EMPTY_UPLOAD_PACE,
  computeFolderTotal,
  type TransferEvent,
  type TransferPort,
  type TransferTask,
  type UploadFolderFailure,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolderTotal,
  type UploadFolders,
  type UploadPace,
} from "../../../src/features/transfers";
import { zhCN } from "../../../src/locales/zh-CN";
import type {
  DropPort, UploadAdmission, UploadCandidate, UploadDroppedEvent, UploadDragPhase, UploadPort,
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
      | { phase: UploadDragPhase }
      | { drop: { count: number } }
      | { largeDrop: { folders: number; filesPerFolder?: number; bytesPerFolder?: number; streaming?: boolean } }
      | { folderScan: { grantId: string; files: number; bytes: number; done: boolean } }
      | { error: { code: string } }) => void;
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
    createdAtMs: 1_766_700_000_000 + partial.position * 1000,
    completedAtMs: null,
    ...partial,
  };
}

function buildLupSeed(lupState: PreviewLupState | undefined): {
  jobs: UploadFolderJob[];
  pace: UploadPace;
  total: UploadFolderTotal;
  failures: Map<string, UploadFolderFailure[]>;
} {
  const failures = new Map<string, UploadFolderFailure[]>();
  const sampleFailures: UploadFolderFailure[] = [
    { taskId: "fail-1", relativePath: "img_0123.jpg", reason: "source_missing" },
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

  if (lupState === "scale-failures") {
    const midJobId = "lup-scale-fail-0151";
    failures.set(
      midJobId,
      Array.from({ length: 105 }, (_, i) => ({
        taskId: `scale-fail-${i + 1}`,
        relativePath: `img_${String(i + 1).padStart(4, "0")}.jpg`,
        reason: i % 2 === 0 ? "source_missing" : "source_unreadable",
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
      total: {
        foldersTotal: 2000,
        foldersDone: 100,
        filesTotal: 1_600_000,
        filesDone: 80_356,
        filesFailed: 0,
        bytesTotal: 2000 * Math.round(420 * MB),
        bytesDone: 100 * Math.round(420 * MB) + Math.round(187 * MB),
        speedBps: Math.round(6.2 * MB),
        secondsLeft: 22_800,
      },
      failures,
    };
  }

  if (lupState === "done") {
    failures.set("lup-job-011", sampleFailures);
    const jobs: UploadFolderJob[] = [
      makeJob({
        jobId: "lup-job-011", position: 1, name: "示例套图 011", state: "done",
        filesTotal: 800, filesDone: 797, filesFailed: 3, bytesTotal: Math.round(418.2 * MB), bytesDone: Math.round(416.8 * MB),
        completedAtMs: 1_766_700_110_000,
      }),
      makeJob({
        jobId: "lup-job-300", position: 2, name: "示例套图 300", state: "done",
        filesTotal: 804, filesDone: 804, bytesTotal: Math.round(420.1 * MB), bytesDone: Math.round(420.1 * MB),
        completedAtMs: 1_766_700_300_000,
      }),
      makeJob({
        jobId: "lup-job-299", position: 3, name: "示例套图 299", state: "done",
        filesTotal: 812, filesDone: 812, bytesTotal: Math.round(424.6 * MB), bytesDone: Math.round(424.6 * MB),
        completedAtMs: 1_766_700_299_000,
      }),
      makeJob({
        jobId: "lup-job-298", position: 4, name: `示例套图 298${LONG_SUFFIX}`, state: "done",
        filesTotal: 836, filesDone: 836, bytesTotal: Math.round(438.9 * MB), bytesDone: Math.round(438.9 * MB),
        completedAtMs: 1_766_700_298_000,
      }),
      makeJob({
        jobId: "lup-job-297", position: 5, name: "示例套图 297", state: "done",
        filesTotal: 790, filesDone: 790, bytesTotal: Math.round(412.8 * MB), bytesDone: Math.round(412.8 * MB),
        completedAtMs: 1_766_700_297_000,
      }),
      makeJob({
        jobId: "lup-job-296", position: 6, name: "示例套图 296", state: "done",
        filesTotal: 816, filesDone: 816, bytesTotal: Math.round(426.3 * MB), bytesDone: Math.round(426.3 * MB),
        completedAtMs: 1_766_700_296_000,
      }),
    ];
    return {
      jobs,
      pace: EMPTY_UPLOAD_PACE,
      total: {
        foldersTotal: 300,
        foldersDone: 300,
        filesTotal: 240_000,
        filesDone: 239_997,
        filesFailed: 3,
        bytesTotal: Math.round(125.4 * 1024 * MB),
        bytesDone: Math.round(125.4 * 1024 * MB),
        speedBps: 0,
        secondsLeft: null,
      },
      failures,
    };
  }

  if (lupState === "full") {
    const jobs: UploadFolderJob[] = [
      makeJob({
        jobId: "lup-job-234", position: 1, name: "示例套图 234", state: "done",
        filesTotal: 812, filesDone: 812, bytesTotal: Math.round(424.6 * MB), bytesDone: Math.round(424.6 * MB),
        completedAtMs: 1_766_700_234_000,
      }),
      makeJob({
        jobId: "lup-job-235", position: 2, name: "示例套图 235", state: "done",
        filesTotal: 798, filesDone: 798, bytesTotal: Math.round(418.2 * MB), bytesDone: Math.round(418.2 * MB),
        completedAtMs: 1_766_700_235_000,
      }),
      makeJob({
        jobId: "lup-job-236", position: 3, name: "示例套图 236", state: "stopped", reason: "space",
        filesTotal: 790, filesDone: 124, bytesTotal: Math.round(412.8 * MB), bytesDone: Math.round(64.8 * MB),
      }),
      makeJob({
        jobId: "lup-job-237", position: 4, name: `示例套图 237${LONG_SUFFIX}`, state: "waiting",
        filesTotal: 804, filesDone: 0, bytesTotal: Math.round(420.1 * MB), bytesDone: 0,
      }),
      makeJob({
        jobId: "lup-job-238", position: 5, name: "示例套图 238", state: "waiting",
        filesTotal: 804, filesDone: 0, bytesTotal: Math.round(420.1 * MB), bytesDone: 0,
      }),
    ];
    return {
      jobs,
      pace: { state: "closed", reason: "space", resumesAtMs: null },
      total: {
        foldersTotal: 300,
        foldersDone: 235,
        filesTotal: 240_000,
        filesDone: 188_200,
        filesFailed: 0,
        bytesTotal: Math.round(125.4 * 1024 * MB),
        bytesDone: Math.round(98.2 * 1024 * MB),
        speedBps: 0,
        secondsLeft: null,
      },
      failures,
    };
  }

  // running / slowed / offline / failures
  failures.set("lup-job-011", sampleFailures);
  const pace: UploadPace = lupState === "slowed"
    ? { state: "closed", reason: "slowed", resumesAtMs: Date.now() + 118_000 }
    : lupState === "offline"
      ? { state: "closed", reason: "network", resumesAtMs: null }
      : EMPTY_UPLOAD_PACE;

  const jobs: UploadFolderJob[] = [
    makeJob({
      jobId: "lup-job-009", position: 1, name: "示例套图 009", state: "done",
      filesTotal: 812, filesDone: 812, bytesTotal: Math.round(424.6 * MB), bytesDone: Math.round(424.6 * MB),
      completedAtMs: 1_766_700_009_000,
    }),
    makeJob({
      jobId: "lup-job-010", position: 2, name: "示例套图 010", state: "done",
      filesTotal: 812, filesDone: 812, bytesTotal: Math.round(423.8 * MB), bytesDone: Math.round(423.8 * MB),
      completedAtMs: 1_766_700_010_000,
    }),
    makeJob({
      jobId: "lup-job-011", position: 3, name: "示例套图 011", state: "done",
      filesTotal: 800, filesDone: 797, filesFailed: 3, bytesTotal: Math.round(418.2 * MB), bytesDone: Math.round(416.8 * MB),
      completedAtMs: 1_766_700_011_000,
    }),
    makeJob({
      jobId: "lup-job-012", position: 4, name: "示例套图 012", state: "running",
      filesTotal: 790, filesDone: 356, bytesTotal: Math.round(412.8 * MB), bytesDone: Math.round(186.0 * MB),
      speedBps: pace.state === "open" ? Math.round(6.2 * MB) : 0,
    }),
    makeJob({
      jobId: "lup-job-013", position: 5, name: `示例套图 013${LONG_SUFFIX}`, state: "waiting",
      filesTotal: 804, filesDone: 0, bytesTotal: Math.round(420.1 * MB), bytesDone: 0,
    }),
    ...(lupState === "running" ? [
      makeJob({
        jobId: "lup-job-014", position: 6, name: "示例套图 014", state: "waiting",
        filesTotal: 804, filesDone: 0, bytesTotal: Math.round(420.1 * MB), bytesDone: 0,
      }),
    ] : []),
  ];

  return {
    jobs,
    pace,
    total: {
      foldersTotal: 300,
      foldersDone: 11,
      filesTotal: 240_000,
      filesDone: 9_640,
      filesFailed: 3,
      bytesTotal: Math.round(125.4 * 1024 * MB),
      bytesDone: Math.round(5.0 * 1024 * MB),
      speedBps: pace.state === "open" ? Math.round(6.2 * MB) : 0,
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
      ...(streaming ? { scanning: true } : {}),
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
    totalBytes: size, emptyDirectoryCount: 0,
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
        const created: UploadFolderJob[] = sources.map((source, idx) => makeJob({
          jobId: `preview-folder-job-${++sequence}`,
          position: folderJobs.length + idx + 1,
          name: source.displayName,
          targetFolderId,
          targetLabel: targetFolderId ? "云盘/套图" : "云盘/根目录",
          state: idx === 0 ? "running" : "waiting",
          filesTotal: source.scanning ? null : source.fileCount,
          bytesTotal: source.scanning ? null : source.totalBytes,
          filesDone: 0,
          bytesDone: 0,
          speedBps: idx === 0 ? Math.round(6.2 * MB) : 0,
        }));
        folderJobs = [...folderJobs, ...created];
        uploadFolderTotal = computeFolderTotal(folderJobs);
        const result: UploadAdmission = {
          requestId,
          items: [],
          folders: created,
          acceptedCount: created.length,
          rejectedCount: 0,
          expandedFileCount: folderFiles,
          emptyDirectoryCount: 0,
        };
        requests.set(requestId, result);
        emitFolders(expectedSessionId, created);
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

      if (action === "pause") {
        folderJobs = folderJobs.map((job) => {
          if ((!all && !targetSet.has(job.jobId)) || !["counting", "waiting", "running"].includes(job.state)) return job;
          const next = { ...job, state: "paused" as const, speedBps: 0 };
          changed.push(next);
          return next;
        });
      } else if (action === "resume") {
        if (all) {
          uploadPace = EMPTY_UPLOAD_PACE;
          emitPace(expectedSessionId);
        }
        let startedRunning = folderJobs.some((job) => job.state === "running");
        folderJobs = folderJobs.map((job) => {
          if ((!all && !targetSet.has(job.jobId)) || (job.state !== "paused" && job.state !== "stopped")) return job;
          const nextState = !startedRunning ? "running" as const : "waiting" as const;
          if (nextState === "running") startedRunning = true;
          const next = {
            ...job,
            state: nextState,
            reason: null,
            speedBps: nextState === "running" ? Math.round(6.2 * MB) : 0,
          };
          changed.push(next);
          return next;
        });
      } else if (action === "cancel" || action === "remove") {
        const kept: UploadFolderJob[] = [];
        for (const job of folderJobs) {
          const match = all
            ? (action === "cancel" ? job.state !== "done" : job.state === "done" && job.filesFailed === 0)
            : targetSet.has(job.jobId);
          if (match) removed.push(job.jobId);
          else kept.push(job);
        }
        folderJobs = kept;
      } else if (action === "retry_failed") {
        folderJobs = folderJobs.map((job) => {
          if ((!all && !targetSet.has(job.jobId)) || job.filesFailed <= 0) return job;
          folderFailures.delete(job.jobId);
          const next = { ...job, state: "waiting" as const, filesFailed: 0, reason: null };
          changed.push(next);
          return next;
        });
      }

      uploadFolderTotal = computeFolderTotal(folderJobs, uploadFolderTotal);
      emitFolders(expectedSessionId, changed, removed);
      return folderSnapshot();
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
  // TRF-DD01/DD02 (preview): a fake drop surface mirroring the host events.
  const dragSubscribers = new Set<(phase: UploadDragPhase) => void>();
  const droppedSubscribers = new Set<(event: UploadDroppedEvent) => void>();
  const pendingDrops = new Map<string, UploadCandidate[]>();
  let dropSeq = 0;
  const dropPort: DropPort = {
    subscribeUploadDrag(onPhase) {
      dragSubscribers.add(onPhase);
      return () => { dragSubscribers.delete(onPhase); };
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
      for (const send of dragSubscribers) send(arg.phase);
      return;
    }
    if ("folderScan" in arg) {
      if (!session) return;
      for (const send of subscribers) {
        send({ kind: "folder_scan", sessionId: session, ...arg.folderScan });
      }
      return;
    }
    if ("largeDrop" in arg) {
      dropSeq += 1;
      const dropId = `preview-large-drop-${dropSeq}`;
      const items = buildLargeFolderCandidates(
        arg.largeDrop.folders,
        arg.largeDrop.filesPerFolder ?? 800,
        arg.largeDrop.bytesPerFolder ?? Math.round(428.032 * MB),
        Boolean(arg.largeDrop.streaming),
      );
      for (const item of items) grants.set(item.sourceGrantId, [item]);
      pendingDrops.set(dropId, items);
      for (const send of dragSubscribers) send("leave");
      for (const send of droppedSubscribers) send({ dropId });
      return;
    }
    if ("drop" in arg) {
      dropSeq += 1;
      const dropId = `preview-drop-${dropSeq}`;
      const candidates = Array.from({ length: arg.drop.count }, (_, index) => {
        const item = candidate(`preview-drop-${dropSeq}-${index}`, `拖入文件${index + 1}.bin`, 4096);
        grants.set(item.sourceGrantId, [item]);
        return item;
      });
      pendingDrops.set(dropId, candidates);
      // Host order (TRF-DD02): the native Drop emits `leave`, then `upload_dropped`.
      for (const send of dragSubscribers) send("leave");
      for (const send of droppedSubscribers) send({ dropId });
      return;
    }
    const error = { code: arg.error.code, messageKey: zhCN.uploads.errorKey(arg.error.code), retry: "none" as const };
    for (const send of droppedSubscribers) send({ dropId: "", error });
  };

  return { transferPort, uploadPort, folderJobsPort, dropPort, dropTest };
}
