import type { DriveEntry, DriveListInput, DriveListOutput, DrivePort } from "../../src/features/files";
import type { SessionPort, SessionStartCallbacks } from "../../src/features/login";
import type { TransferEvent, TransferPort, TransferTask } from "../../src/features/transfers";
import type { UploadAdmission, UploadCandidate, UploadPort } from "../../src/features/uploads";
import type { CloudPort } from "../../src/features/cloud-downloads";
import type { ArchivePort } from "../../src/features/archive";
import { directoryEntries, driveFixtures, entryDetails } from "../fixtures/drive";
import { createSyntheticTransferPort } from "./transfers";
import type { TrashPort } from "../../src/features/trash";
import { attachSyntheticWrites } from "./writes";
import { createSyntheticCloud } from "./cloud";
import { createSyntheticArchive } from "./archive";
import { createSyntheticSearch, type PreviewSearchPhase } from "./search";
import type { SearchPort } from "../../src/features/search";
import { createSyntheticSettingsPort, type PreviewSettingsMode } from "./settings";
import type { SettingsPort } from "../../src/features/settings";
import { createSyntheticAccountPort, type PreviewAccountMode } from "./account";
import type { AccountPort } from "../../src/features/account";

export type PreviewScenarioId =
  | "normal"
  | "pagination"
  | "auth-slow"
  | "auth-launch-fail"
  | "auth-storage-fail"
  | "root-fail-once"
  | "append-fail-once"
  | "slow-travel-race"
  | "details-fail-once"
  | "pagination-evicted"
  | "transfer-fail-once"
  | "transfer-capability-off"
  | "transfer-dest-unavailable"
  | "transfer-pick-cancel"
  | "transfer-missing-file"
  | "transfer-delete-fail"
  | "transfer-mixed"
  | "ui-active-transfers"
  | "m4-writes"
  | "m4-scope-change"
  | "m4-create-load-fail"
  | "m5a-uploads"
  | "m5a-upload-recovery"
  | "m5b"
  | "m5c-tar"
  | "large-folder"
  | "m7a"
  | "m7b"
  | "quota-normal"
  | "quota-near-full"
  | "viewer-image-ok"
  | "viewer-load-fail"
  | "viewer-single"
  | "viewer-portrait"
  | "viewer-boundary"
  | "viewer-preview-unsupported"
  | "viewer-text-ok"
  | "viewer-text-truncated"
  | "history-list"
  | "history-grid"
  | "history-empty"
  | "history-error";

export interface PreviewPortsOptions {
  scenario: PreviewScenarioId;
  baseDelayMs?: number;
  geometry?: boolean;
  searchPhase?: PreviewSearchPhase;
  settingsMode?: PreviewSettingsMode;
  accountMode?: PreviewAccountMode;
  webManagement?: boolean;
  activeTransfers?: boolean;
  driveTest?: { beforeList: (input: DriveListInput) => Promise<void>; gets: { entryId: string; localOnly: boolean }[] };
}

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

const LONG_FOLDER_NAME = "这是一个用于验证单行省略号和完整标题提示的超长文件夹名称并且继续延伸以确保页面标题也会按可用宽度正确截断";

export function createSyntheticPorts(options: PreviewPortsOptions): {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  transferPort: TransferPort;
  canDownload: boolean;
  uploadPort?: UploadPort;
  trashPort?: TrashPort;
  cloudPort?: CloudPort;
  canCreateCloud: boolean;
  canListCloud: boolean;
  canReconcileCloud: boolean;
  canRemoveCloud: boolean;
  archivePort?: ArchivePort;
  canArchive: boolean;
  canExtractArchive: boolean;
  searchPort?: SearchPort;
  searchCalls?: { query: number; status: number; rebuild: number; cancel: number };
  settingsPort?: SettingsPort;
  accountPort?: AccountPort;
  tarNameManagedByServer: boolean;
} {
  let attemptCounter = 0;
  let activeTimers = new Map<string, number[]>();
  let authAttempts = 0;
  let rootFailedOnce = false;
  let appendFailedOnce = false;
  let errorDirFailedOnce = false;
  let detailFailedOnce = false;
  let evictedOnce = false;
  let activeSessionId: string | null = null;
  const records = driveFixtures.map((row) => ({ ...row, entry: { ...row.entry } }));
  let newDirectoryFailed = false;

  const baseDelay = options.baseDelayMs ?? 60;

  const clearTimers = (attemptId: string) => {
    const ids = activeTimers.get(attemptId) ?? [];
    for (const id of ids) {
      window.clearTimeout(id);
    }
    activeTimers.delete(attemptId);
  };

  const sessionPort: SessionPort = {
    async startLogin(callbacks: SessionStartCallbacks) {
      authAttempts += 1;
      if (options.scenario === "auth-launch-fail" && authAttempts === 1) {
        throw {
          code: "launch_failed",
          messageKey: "auth.launch_failed",
          retry: "manual",
        };
      }

      attemptCounter += 1;
      const attemptId = `preview-attempt-${attemptCounter}`;
      const waitMs = options.scenario === "auth-slow" ? 900 : baseDelay;
      const verifyMs = options.scenario === "auth-slow" ? 250 : baseDelay;

      callbacks.onWaitingBrowser(attemptId);

      const t1 = window.setTimeout(() => {
        callbacks.onReturnedToApp(attemptId);
      }, waitMs);

      const t2 = window.setTimeout(() => {
        if (options.scenario === "auth-storage-fail" && authAttempts === 1) {
          callbacks.onResult({
            ok: false,
            attemptId,
            error: {
              code: "storage_failed",
              messageKey: "auth.storage_failed",
              retry: "manual",
            },
          });
          return;
        }
        const sessionId = `fixture-session-${attemptCounter}`;
        activeSessionId = sessionId;
        callbacks.onResult({
          ok: true,
          attemptId,
          session: {
            sessionId,
            accountLabel: attemptCounter % 2 === 1 ? "演示账号 A" : "演示账号 B",
          },
        });
      }, waitMs + verifyMs);

      activeTimers.set(attemptId, [t1, t2]);
      return { attemptId };
    },

    async cancelLogin(attemptId: string) {
      clearTimers(attemptId);
    },

    async logout(sessionId: string) {
      if (activeSessionId === sessionId) {
        activeSessionId = null;
      }
    },
  };

  function accountFor(expectedSessionId: string) {
    if (expectedSessionId !== activeSessionId) {
      throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
    }
    return attemptCounter % 2 === 1 ? "synthetic-a" : "synthetic-b";
  }

  const notFound = { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
  const drivePort: DrivePort = {
    async listDirectory(input: DriveListInput): Promise<DriveListOutput> {
      await options.driveTest?.beforeList(input);
      const delay =
        options.scenario === "slow-travel-race" && input.parentId === "fixture-folder-travel"
          ? 700
          : baseDelay;

      await wait(delay);

      const account = accountFor(input.expectedSessionId);

      if (
        options.scenario === "root-fail-once" &&
        input.parentId === null &&
        !input.cursor &&
        !rootFailedOnce
      ) {
        rootFailedOnce = true;
        throw {
          code: "network_failed",
          messageKey: "drive.load_failed",
          retry: "manual",
        };
      }

      if (
        options.scenario === "append-fail-once" &&
        input.parentId === null &&
        input.cursor != null &&
        !appendFailedOnce
      ) {
        appendFailedOnce = true;
        throw {
          code: "network_failed",
          messageKey: "drive.append_failed",
          retry: "manual",
        };
      }

      if (input.parentId === "fixture-folder-error" && !errorDirFailedOnce) {
        errorDirFailedOnce = true;
        throw {
          code: "network_failed",
          messageKey: "drive.load_failed",
          retry: "manual",
        };
      }

      if (options.scenario === "pagination-evicted" && input.cursor && !evictedOnce) {
        evictedOnce = true;
        throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
      }
      if (options.scenario === "m4-create-load-fail" && input.parentId?.startsWith("preview-new-") && !newDirectoryFailed) {
        newDirectoryFailed = true;
        throw { code: "network_failed", messageKey: "drive.load_failed", retry: "manual" };
      }
      if (options.scenario === "large-folder" && input.parentId === null) {
        const categories = ["folder", "video", "image", "doc", "audio", "archive", "other"] as const;
        const syntheticItems: DriveEntry[] = Array.from({ length: 1000 }, (_, index) => {
          const category = categories[index % categories.length]!;
          const isFolder = category === "folder";
          return {
            id: `large-item-${index}`,
            name: index === 0 ? LONG_FOLDER_NAME
              : `${isFolder ? "合成目录" : "合成文件"}-${String(index + 1).padStart(4, "0")}${isFolder ? "" : ".mp4"}`,
            kind: isFolder ? "folder" : "file",
            category,
            sizeBytes: isFolder ? null : 1024 * 1024 * ((index % 50) + 1),
            modifiedAt: "2026-11-22T18:12:00+08:00",
            starred: index % 17 === 0,
          };
        });
        return {
          items: syntheticItems,
          nextCursor: null,
        };
      }
      if (options.scenario === "large-folder" && /^large-item-\d+$/.test(input.parentId ?? "")) {
        return {
          items: Array.from({ length: 24 }, (_, index) => ({
            id: `large-child-${index}`,
            name: `子目录文件-${String(index + 1).padStart(2, "0")}.txt`,
            kind: "file" as const,
            category: "doc" as const,
            sizeBytes: 1024 * (index + 1),
            modifiedAt: "2026-11-22T18:12:00+08:00",
            starred: false,
          })),
          nextCursor: null,
        };
      }
      const entries = directoryEntries(account, input, Boolean(options.geometry), records);
      if (!entries) throw notFound;
      const width = input.parentId === "fixture-folder-travel" ? 4 : input.parentId === "fixture-folder-dup" ? 1 : 8;
      const start = input.cursor ? Number(input.cursor) : 0;
      const end = start + width;
      const repeated = input.parentId === "fixture-folder-dup" && start > 0;
      return {
        items: entries.slice(start, end).map((entry) => ({ ...entry })),
        nextCursor: repeated ? input.cursor! : end < entries.length ? String(end) : null,
      };
    },
    async getEntry(input) {
      options.driveTest?.gets.push({ entryId: input.entryId, localOnly: input.localOnly === true });
      await wait(baseDelay);
      const account = accountFor(input.expectedSessionId);
      const largeFolderMatch = /^large-item-(\d+)$/.exec(input.entryId);
      if (options.scenario === "large-folder" && largeFolderMatch && Number(largeFolderMatch[1]) % 7 === 0) {
        const folderIndex = Number(largeFolderMatch[1]);
        const folderName = folderIndex === 0 ? LONG_FOLDER_NAME : `合成目录-${String(folderIndex + 1).padStart(4, "0")}`;
        return {
          id: input.entryId,
          name: folderName,
          kind: "folder" as const,
          category: "folder" as const,
          sizeBytes: null,
          modifiedAt: "2026-11-22T18:12:00+08:00",
          starred: true,
          locationPath: [{ id: null, name: "全部文件" }],
          createdAt: null,
          folderStats: { folderCount: 0, fileCount: 24, totalSizeBytes: 0, partial: false },
          addSource: null,
          sourceLink: null,
        };
      }
      if (options.scenario === "details-fail-once" && !detailFailedOnce) {
        detailFailedOnce = true;
        throw { code: "network_failed", messageKey: "drive.details_failed", retry: "manual" };
      }
      const detail = entryDetails(account, input.entryId, records);
      if (!detail) throw notFound;
      return detail;
    },
    async requestThumbnailHandles(input) {
      const tinyPng = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
      return input.entries.map((item) => ({
        entryId: item.entryId,
        url: item.entryId === "thumb-fail" ? "invalid://broken" : tinyPng,
      }));
    },
    async cancelThumbnails() {
      // No-op in preview mode.
    },
    async displayList(input) {
      const account = accountFor(input.expectedSessionId);
      const storageKey = `mp_preview_display_modes_${options.scenario}_${account}`;
      try {
        const raw = window.localStorage.getItem(storageKey);
        if (!raw) return { entries: [] };
        const parsed = JSON.parse(raw);
        return { entries: Array.isArray(parsed) ? parsed : [] };
      } catch {
        return { entries: [] };
      }
    },
    async displaySet(input) {
      const account = accountFor(input.expectedSessionId);
      const storageKey = `mp_preview_display_modes_${options.scenario}_${account}`;
      let entries: import("../../src/features/files").FolderDisplayMode[] = [];
      try {
        const raw = window.localStorage.getItem(storageKey);
        if (raw) {
          const parsed = JSON.parse(raw);
          if (Array.isArray(parsed)) entries = parsed;
        }
      } catch {
        entries = [];
      }
      const isGlobal = input.folderKey === "global";
      const prev = entries.find((e) => e.folderKey === input.folderKey);
      const merged: import("../../src/features/files").FolderDisplayMode = {
        folderKey: input.folderKey,
        sortField: input.sortField ?? prev?.sortField ?? null,
        sortDirection: input.sortDirection ?? prev?.sortDirection ?? null,
        pinFoldersTop: input.pinFoldersTop ?? prev?.pinFoldersTop ?? null,
        viewType: input.viewType ?? prev?.viewType ?? null,
        orderSettingGlobal: isGlobal ? (input.orderSettingGlobal ?? prev?.orderSettingGlobal ?? false) : false,
        viewSettingGlobal: isGlobal ? (input.viewSettingGlobal ?? prev?.viewSettingGlobal ?? false) : false,
        updatedAtMs: Date.now(),
      };
      const next = entries.filter((e) => e.folderKey !== input.folderKey);
      next.push(merged);
      try {
        window.localStorage.setItem(storageKey, JSON.stringify(next));
      } catch {
        // Ignore storage quota errors in preview mode.
      }
      return merged;
    },
  };
  if (options.scenario === "m7a" || options.scenario === "m7b") {
    // M7a only: facet nav must stay hidden in every other golden scenario.
    drivePort.listFacet = async (input) => {
      await wait(baseDelay);
      const account = accountFor(input.expectedSessionId);
      const rows = records.filter((record) => record.account === account);
      const entries = rows
        .filter((record) => (input.facet === "starred" ? record.entry.starred : true))
        .filter((record) => {
          switch (input.filterCategory ?? "all") {
            case "folder": return record.entry.kind === "folder";
            case "video": return record.entry.category === "video";
            case "file": return record.entry.kind === "file";
            default: return true;
          }
        })
        .map((record) => record.entry)
        .sort((a, b) => (b.modifiedAt ?? "").localeCompare(a.modifiedAt ?? ""));
      const start = input.cursor ? Number(input.cursor) : 0;
      const width = 8;
      return {
        items: entries.slice(start, start + width).map((entry) => ({ ...entry })),
        nextCursor: start + width < entries.length ? String(start + width) : null,
      };
    };
  }

  const transferScenario = options.scenario === "m7b" && options.activeTransfers
    ? "ui-active-transfers"
    : options.scenario;
  const { transferPort, canDownload } = createSyntheticTransferPort({
    scenario: transferScenario,
    baseDelayMs: options.baseDelayMs,
    accountFor,
  });

  const uploadPreview = options.scenario.startsWith("m5a-");
  const m5bPreview = options.scenario === "m5b" || options.scenario === "m5c-tar";
  const m7bPreview = options.scenario === "m7b" || options.scenario === "quota-normal" || options.scenario === "quota-near-full";
  const uploadsPreview = uploadPreview || m5bPreview || (m7bPreview && !options.activeTransfers);
  const writes = options.scenario.startsWith("m4-") || uploadsPreview || options.scenario === "m7a" || m7bPreview
    ? attachSyntheticWrites(drivePort, records, accountFor, options.scenario === "m4-scope-change")
    : undefined;
  const trashPort = options.scenario.startsWith("m4-") || uploadPreview || m7bPreview ? writes : undefined;
  const cloudPort = m5bPreview || m7bPreview ? createSyntheticCloud(accountFor) : undefined;
  const archivePort = m5bPreview || m7bPreview ? createSyntheticArchive(accountFor) : undefined;
  const search = options.scenario === "m7a" || m7bPreview
    ? createSyntheticSearch(accountFor, options.searchPhase ?? "active")
    : undefined;
  const settingsPort = m7bPreview
    ? createSyntheticSettingsPort(options.settingsMode)
    : undefined;
  const accountPort = m7bPreview
    ? createSyntheticAccountPort(options.scenario === "quota-near-full" ? "near-full" : options.accountMode, options.webManagement)
    : undefined;
  return {
    sessionPort, drivePort, transferPort, canDownload, trashPort,
    ...(search ? { searchPort: search.searchPort, searchCalls: search.calls } : {}),
    ...(settingsPort ? { settingsPort } : {}),
    ...(accountPort ? { accountPort } : {}),
    tarNameManagedByServer: false,
    ...(uploadsPreview ? syntheticUploads(transferPort, accountFor, options.scenario === "m5a-upload-recovery") : {}),
    ...(cloudPort ? { cloudPort } : {}),
    canCreateCloud: Boolean(cloudPort),
    canListCloud: Boolean(cloudPort),
    canReconcileCloud: Boolean(cloudPort),
    canRemoveCloud: Boolean(cloudPort),
    ...(archivePort ? { archivePort } : {}),
    canArchive: Boolean(archivePort),
    canExtractArchive: Boolean(archivePort),
  };
}

function syntheticUploads(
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
