import type { TransferEvent, TransferPort, TransferTask } from "../../../src/features/transfers";
import type { UploadAdmission, UploadCandidate, UploadPort } from "../../../src/features/uploads";

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function syntheticUploads(
  downloads: TransferPort, accountFor: (id: string) => string, recovery: boolean,
): { transferPort: TransferPort; uploadPort: UploadPort } {
  let session: string | undefined;
  let revision = 0;
  let sequence = 0;
  let filePicks = 0;
  let downloadTasks: TransferTask[] = [];
  const tasks = new Map<string, TransferTask>();
  const grants = new Map<string, UploadCandidate[]>();
  const requests = new Map<string, UploadAdmission>();
  const subscribers = new Set<(event: TransferEvent) => void>();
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
  }
  const snapshot = (sessionId: string) => ({ sessionId, revision, tasks: [...downloadTasks, ...tasks.values()] });
  const emit = (id: string) => {
    revision += 1;
    for (const send of subscribers) send({ kind: "snapshot", ...snapshot(id) });
  };
  const candidate = (id: string, name: string, size: number): UploadCandidate => ({
    sourceGrantId: id, kind: "file", displayName: name, relativeDir: "", fileCount: 1,
    totalBytes: size, emptyDirectoryCount: 0,
  });

  const uploadPort: UploadPort = {
    async pickUploadSources({ mode, expectedSessionId }) {
      activate(expectedSessionId);
      if (mode === "files" && ++filePicks === 2 && !recovery) return { cancelled: true, candidates: [] };
      if (mode === "folder") {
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
      const items = [...new Set(sourceGrantIds)].flatMap((id) => (grants.get(id) ?? []).map((source) => ({
        candidate: source, uploadId: `preview-up-${++sequence}`, errorCode: null, emptyDirectory: false,
      })));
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
      if (expectedSessionId === session) {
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
  return { transferPort, uploadPort };
}
