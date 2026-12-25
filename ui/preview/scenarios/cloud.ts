import type {
  CloudAdmissionItem,
  CloudPage,
  CloudPort,
  CloudSnapshot,
  CloudTask,
  LineCheck,
  LineStatus,
} from "../../src/features/cloud-downloads";
import type { TarTaskSnapshot } from "../../src/domain/cloud";
import { rawFixtures } from "../fixtures/sources";
import type { SyntheticTarRun } from "./tar";

interface FixtureTask {
  account: string;
  taskId: string;
  kind: "url" | "magnet" | "torrent";
  state: CloudTask["state"];
  name: string;
  sizeBytes: number;
  progressPermille: number;
  errorCode: string | null;
}

const fixtureTasks: FixtureTask[] = rawFixtures.cloudTasks.trimEnd().split(/\r?\n/).slice(1).map((line) => {
  const [account, taskId, kind, state, name, size, progress, error] = line.split("\t");
  return {
    account: account!,
    taskId: taskId!,
    kind: kind as FixtureTask["kind"],
    state: state as CloudTask["state"],
    name: name!,
    sizeBytes: Number(size),
    progressPermille: Number(progress),
    errorCode: error ? error : null,
  };
});

const PAGE_SIZE = 3;

/** CLIP-3c: a tiny inline stand-in for the proxied thumbnail the desktop
 *  would normally serve from `mypikpak-thumb://`. */
const CLIP3_PREVIEW_THUMB =
  "data:image/gif;base64,R0lGODlhAQABAIAAAP+hns3Oyv///yH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==";

function lineCheck(index: number, status: LineStatus, hint = "", sizeBytes: number | null = null): LineCheck {
  const kind = status === "valid_url" ? "url" : status === "valid_magnet" ? "magnet"
    : status === "torrent_path" ? "torrent" : null;
  return { index, status, kind, displayHint: hint, sizeBytes };
}

export function createSyntheticCloud(
  accountFor: (sessionId: string) => string,
  extraActiveRows = 0,
  snapshotOptions: { netSnapshots?: boolean; netSnapshotFail?: boolean; netSnapshotDelayMs?: number } = {},
  linkPreviewMode = "",
  failCreate = false,
  convertTar?: (action: "pack" | "unpack", expectedSessionId: string, entryIds: string[]) => SyntheticTarRun,
): CloudPort {
  let session: string | null = null;
  let revision = 0;
  let sequence = 0;
  let polling = true;
  let tasks: CloudTask[] = [];
  let pending: { operationId: string; lineIndex: number }[] = [];
  let clipboardReads = 0;
  let tarTasks: TarTaskSnapshot[] = [];
  const subscribers = new Set<(snapshot: CloudSnapshot) => void>();

  const activate = (expectedSessionId: string) => {
    const account = accountFor(expectedSessionId);
    if (session === expectedSessionId) return;
    session = expectedSessionId;
    revision = 0;
    sequence = 0;
    polling = true;
    pending = [];
    tarTasks = [];
    tasks = fixtureTasks.filter((task) => task.account === account).map((task) => ({
      taskId: task.taskId,
      kind: task.kind,
      state: task.state,
      fileName: task.name,
      sizeBytes: task.sizeBytes,
      progressPermille: task.progressPermille,
      errorCode: task.errorCode,
    }));
    // BUB-2a e2e: opt-in long list so the scroll container is exercised
    // without changing the fixture the pixel gate depends on.
    for (let index = 0; index < extraActiveRows; index += 1) {
      tasks.push({
        taskId: `preview-bubble-${index + 1}`,
        kind: "url",
        state: index % 2 === 0 ? "running" : "queued",
        fileName: `滚动任务 ${index + 1}.mkv`,
        sizeBytes: 4 * 1024 * 1024,
        progressPermille: 250,
        errorCode: null,
      });
    }
  };

  const snapshot = (): CloudSnapshot => {
    const active = tasks.filter((task) => ["queued", "running", "paused"].includes(task.state));
    const unresolved = tasks.filter((task) => task.state === "outcome_unknown");
    let transferredBytes = 0;
    let totalBytes = 0;
    for (const task of active) {
      const size = task.sizeBytes ?? 0;
      totalBytes += size;
      transferredBytes += Math.round(size * (task.progressPermille / 1000));
    }
    return {
      sessionId: session ?? "",
      revision,
      polling,
      unavailable: false,
      active,
      unresolved,
      finished: tasks.filter((task) => task.completedAt),
      completedCount: tasks.filter((task) => task.state === "completed").length,
      failedCount: tasks.filter((task) => task.state === "failed").length,
      transferredBytes,
      totalBytes,
      tarTasks,
    };
  };

  const emit = () => {
    revision += 1;
    if (!session) return;
    const value = snapshot();
    for (const send of subscribers) send(value);
  };

  const answerTime = () => new Promise((resolve) => window.setTimeout(resolve, 250));
  const settle = (taskId: string) => {
    window.setTimeout(() => {
      tasks = tasks.map((task) => task.taskId === taskId
        ? { ...task, state: "completed", progressPermille: 1000, completedAt: new Date().toISOString() } : task);
      emit();
    }, 1200);
  };

  const port: CloudPort = {
    async createTarPack({ expectedSessionId, entryIds, fileName }) {
      activate(expectedSessionId);
      await answerTime();
      const operationId = `preview-tar-${++sequence}`;
      const run = convertTar && !fileName.includes("失败") ? convertTar("pack", expectedSessionId, entryIds)
        : { convertedIds: [], stoppedId: entryIds[0] ?? null, errorCode: "tar_pack_failed" };
      tarTasks = [{ operationId, state: run.stoppedId ? "failed" : "confirmed", fileName: fileName || null, originLabel: null,
        errorCode: run.errorCode }, ...tarTasks];
      emit();
      return { operationId, state: run.stoppedId ? "failed" : "pending", replayed: false, ...run };
    },
    unpackTar: convertTar ? async ({ expectedSessionId, entryIds }) => {
      activate(expectedSessionId);
      await answerTime();
      const run = convertTar("unpack", expectedSessionId, entryIds);
      return { operationId: `preview-tar-${++sequence}`, state: run.stoppedId ? "failed" : "confirmed", replayed: false, ...run };
    } : undefined,
    async getTarStatus({ expectedSessionId, operationId }) {
      activate(expectedSessionId);
      return tarTasks.find((task) => task.operationId === operationId) ?? { operationId, state: "outcome_unknown", fileName: null, originLabel: null, errorCode: null };
    },
    async pickTorrent() {
      return { cancelled: false, grantId: "preview-torrent-grant", displayName: "示例种子.torrent" };
    },

    async precheck({ lines, torrents }) {
      const seen = new Set<string>();
      const checks = lines.map(({ index, text }) => {
        const trimmed = text.trim();
        if (trimmed.length === 0) return lineCheck(index, "empty");
        const normalized = trimmed.toLowerCase();
        if (seen.has(normalized)) return lineCheck(index, "duplicate", "与前面的行重复");
        if (/^magnet:\?/i.test(trimmed)) {
          seen.add(normalized);
          return lineCheck(index, "valid_magnet", "磁力链接");
        }
        if (/^https?:\/\//i.test(trimmed)) {
          seen.add(normalized);
          return lineCheck(index, "valid_url", new URL(trimmed).hostname);
        }
        // SPC-B05: an ed2k link states its own size, exactly as the real precheck does.
        const ed2k = /^ed2k:\/\/\|file\|([^|]*)\|(\d+)\|([0-9a-f]{32})\|\/$/i.exec(trimmed);
        if (ed2k) {
          seen.add(normalized);
          return lineCheck(index, "valid_url", ed2k[1]!, Number(ed2k[2]));
        }
        return lineCheck(index, "invalid_format");
      });
      for (const torrent of torrents) {
        checks.push(lineCheck(torrent.index, "torrent_path", "示例种子.torrent"));
      }
      return checks.sort((left, right) => left.index - right.index);
    },

    async createTasks({ expectedSessionId, targetFolderId, lines }) {
      activate(expectedSessionId);
      const items: CloudAdmissionItem[] = [];
      for (const line of lines) {
        if (failCreate && line.grantId) {
          items.push({ index: line.index, operationId: line.operationId, taskId: null,
            errorCode: "drive_space_full", outcome: "failed" });
          break;
        }
        const text = line.text ?? "";
        // SPC-B01/B03: the quota refusal ends the submission; the rest is unsent.
        if (text.includes("spacefull")) {
          items.push({ index: line.index, operationId: line.operationId, taskId: null,
            errorCode: "drive_space_full", outcome: "failed" });
          break;
        }
        if (text.includes("lost")) {
          pending = [...pending, { operationId: line.operationId, lineIndex: line.index }];
          items.push({ index: line.index, operationId: line.operationId, taskId: null,
            errorCode: "outcome_unknown", outcome: "outcome_unknown" });
          continue;
        }
        if (text.includes("reject")) {
          items.push({ index: line.index, operationId: line.operationId, taskId: null,
            errorCode: "cloud_input_invalid", outcome: "failed" });
          continue;
        }
        sequence += 1;
        const taskId = `preview-cloud-${sequence}`;
        const fileName = line.kind === "torrent" ? "示例种子内容.mkv" : `云下载任务 ${line.index + 1}`;
        tasks = [{
          taskId,
          kind: line.kind,
          state: "running",
          fileName,
          sizeBytes: 8 * 1024 * 1024,
          progressPermille: targetFolderId ? 120 : 80,
          errorCode: null,
        }, ...tasks];
        // CLIP-3b: the preview card reads these; the thumbnail is a local
        // data: stand-in because the preview host has no thumb protocol.
        items.push({ index: line.index, operationId: line.operationId, taskId,
          errorCode: null, outcome: "confirmed",
          fileName, fileSize: 8 * 1024 * 1024,
          thumbnailPreviewUrl: line.kind === "magnet" ? CLIP3_PREVIEW_THUMB : null });
        settle(taskId);
      }
      emit();
      return items;
    },

    async reconcileSubmission({ expectedSessionId, operationId }) {
      activate(expectedSessionId);
      const entry = pending.find((item) => item.operationId === operationId);
      if (!entry) return { operationId, outcome: "unknown", taskId: null };
      pending = pending.filter((item) => item.operationId !== operationId);
      sequence += 1;
      const taskId = `preview-cloud-${sequence}`;
      tasks = [{ taskId, kind: "magnet", state: "completed", fileName: `云下载任务 ${entry.lineIndex + 1}`,
        sizeBytes: 8 * 1024 * 1024, progressPermille: 1000, errorCode: null }, ...tasks];
      emit();
      return { operationId, outcome: "confirmed", taskId };
    },

    async listTasks({ expectedSessionId, cursor }): Promise<CloudPage> {
      activate(expectedSessionId);
      const start = cursor ? Number(cursor) : 0;
      const end = start + PAGE_SIZE;
      return {
        tasks: tasks.slice(start, end),
        nextCursor: end < tasks.length ? String(end) : null,
        pending: [...pending],
      };
    },

    subscribe({ expectedSessionId, onEvent }) {
      activate(expectedSessionId);
      subscribers.add(onEvent);
      onEvent(snapshot());
      return () => {
        subscribers.delete(onEvent);
      };
    },

    async setPolling({ expectedSessionId, enabled }) {
      activate(expectedSessionId);
      polling = enabled;
      emit();
      return { enabled };
    },

    async removeTask({ expectedSessionId, taskId }) {
      activate(expectedSessionId);
      tasks = tasks.filter((task) => task.taskId !== taskId);
      emit();
      return true;
    },

    async clearTasks({ expectedSessionId, scope }) {
      activate(expectedSessionId);
      const before = tasks.length;
      tasks = scope === "completed"
        ? tasks.filter((task) => task.state !== "completed" && task.state !== "failed")
        : scope === "active"
          ? tasks.filter((task) => task.state === "completed" || task.state === "failed")
          : [];
      emit();
      return { cleared: before - tasks.length };
    },

    // CLD-PV e2e fixture: cover / no cover / switch off / CLD-09 blockers.
    async linkPreview({ expectedSessionId }) {
      activate(expectedSessionId);
      await new Promise((resolve) => setTimeout(resolve, 120));
      const base = {
        name: "演示合集", size: 14799165823, fileCount: 3, isFolder: true,
        coverDataUrl: CLIP3_PREVIEW_THUMB as string | null,
      };
      if (linkPreviewMode === "off") return { preview: null, resourceStatus: "ok" as const };
      if (linkPreviewMode === "limited") return { preview: base, resourceStatus: "limited" as const };
      if (linkPreviewMode === "error") return { preview: base, resourceStatus: "error" as const };
      if (linkPreviewMode === "nocover") {
        return {
          preview: { ...base, name: "演示文件.mkv", fileCount: 1, isFolder: false, coverDataUrl: null },
          resourceStatus: "ok" as const,
        };
      }
      if (linkPreviewMode === "long") {
        return {
          preview: { ...base, name: "ABW-118 演示合集 超长标题用于检查卡片内的换行与截断是否保持在边缘内不会溢出到窗口之外 这是一个八十字符左右的名称" },
          resourceStatus: "ok" as const,
        };
      }
      if (linkPreviewMode === "cover") return { preview: base, resourceStatus: "ok" as const };
      // Existing scenarios keep the plain card; only CLD-PV opts in.
      return { preview: null, resourceStatus: "ok" as const };
    },
    async readClipboardMagnet({ expectedSessionId }) {
      activate(expectedSessionId);
      clipboardReads += 1;
      return clipboardReads % 2 === 1
        ? { grantId: "preview-clipboard-magnet", displayHint: "磁力链接 · 已从剪贴板读取" }
        : null;
    },
  };
  if (snapshotOptions.netSnapshots) {
    const baseList = port.listTasks;
    port.loadSnapshot = async () => {
      await new Promise<void>((resolve) => window.setTimeout(resolve, 10));
      return {
        tasks: [{
          taskId: "snapshot-cloud", kind: "url", state: "running", fileName: "快照任务.mkv",
          sizeBytes: 1024, progressPermille: 400, errorCode: null,
        }],
        nextCursor: null,
        pending: [],
      };
    };
    port.listTasks = async (input) => {
      if (snapshotOptions.netSnapshotDelayMs) {
        await new Promise<void>((resolve) => window.setTimeout(resolve, snapshotOptions.netSnapshotDelayMs));
      }
      if (snapshotOptions.netSnapshotFail) {
        throw { code: "network_failed", messageKey: "cloud.network_failed", retry: "manual" };
      }
      return baseList(input);
    };
  }
  return port;
}
