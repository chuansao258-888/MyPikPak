// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import { rowOffsetInWindowedList, windowedSliceForBounds } from "../../src/components/useWindowedList";
import {
  EMPTY_UPLOAD_PACE,
  TransfersPage,
  computeFolderTotal,
  parseUploadFolderStreamEvent,
  sortFolderJobs,
  type TransferEvent,
  type UploadFolderFailure,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolders,
  type UploadPace,
} from "../../src/features/transfers";
import {
  UploadConfirmDialog,
  isLargeFolderDrop,
  type DropPort,
  type UploadCandidate,
  type UploadDragEvent,
  type UploadDroppedEvent,
  type UploadPort,
} from "../../src/features/uploads";
import { deferred, port, snapshot, task } from "./transfer-fixture";

afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

const session = { sessionId: "session-1", accountLabel: "测试账号" };
const MB = 1024 * 1024;
const GB = 1024 * 1024 * 1024;

function makeJob(partial: Partial<UploadFolderJob> & Pick<UploadFolderJob, "jobId" | "position" | "name" | "state">): UploadFolderJob {
  return {
    targetFolderId: "folder-target",
    targetLabel: "云盘/套图",
    reason: null,
    filesTotal: 800,
    bytesTotal: Math.round(420 * MB),
    filesDone: 0,
    bytesDone: 0,
    filesFailed: 0,
    filesSkipped: 0,
    sending: false,
    speedBps: 0,
    createdAtMs: 1_766_700_000_000 + partial.position * 1000,
    completedAtMs: null,
    ...partial,
  };
}

function makeFolders(
  jobs: UploadFolderJob[],
  options: { revision?: number; pace?: UploadPace; total?: UploadFolders["total"] } = {},
): UploadFolders {
  return {
    revision: options.revision ?? 0,
    jobs,
    pace: options.pace ?? EMPTY_UPLOAD_PACE,
    total: options.total ?? computeFolderTotal(jobs),
  };
}

function makeFolderPort(
  initial: UploadFolders,
  failuresByJob: Record<string, UploadFolderFailure[]> = {},
): UploadFolderJobsPort {
  return {
    getUploadFolders: vi.fn().mockResolvedValue(initial),
    controlUploadFolders: vi.fn().mockResolvedValue(initial),
    listUploadFolderFailures: vi.fn(async ({ jobId, cursor }) => {
      const list = failuresByJob[jobId] ?? [];
      const offset = cursor ? Number.parseInt(cursor, 10) : 0;
      const items = list.slice(offset, offset + 100);
      const next = offset + items.length;
      return { items, nextCursor: next < list.length ? String(next) : null };
    }),
    listUploadFolderFiles: vi.fn(async ({ jobId, filter, offset, limit }) => {
      const list = failuresByJob[jobId] ?? [];
      const failedItems = list.map((f) => ({
        path: f.relativePath,
        sizeBytes: 1024,
        state: "failed" as const,
        bytesDone: 0,
        speedBps: 0,
        reason: f.reason,
      }));
      const source = filter === "failed" || filter === "all" ? failedItems : [];
      return {
        sourceReadable: true,
        total: source.length,
        counts: { sending: 0, waiting: 0, done: 0, failed: failedItems.length },
        items: source.slice(offset, offset + limit),
      };
    }),
  };
}

function dropHarness() {
  let onDrag: ((event: UploadDragEvent) => void) | null = null;
  let onDropped: ((event: UploadDroppedEvent) => void) | null = null;
  let seq = 0;
  const takeDroppedSources = vi.fn().mockResolvedValue({ cancelled: false, candidates: [] });
  const dropPort: DropPort = {
    subscribeUploadDrag(cb) { onDrag = cb; return () => { onDrag = null; }; },
    subscribeUploadDropped(cb) { onDropped = cb; return () => { onDropped = null; }; },
    takeDroppedSources,
  };
  return {
    dropPort,
    takeDroppedSources,
    dropped: (event: Omit<UploadDroppedEvent, "dropToken"> & { dropToken?: string }) => act(() => {
      const dropToken = event.dropToken ?? `tok-${++seq}`;
      onDrag?.({ phase: "drop", dropToken });
      onDropped?.({ ...event, dropToken });
    }),
  };
}

function mountApp(options: {
  uploadPort?: UploadPort;
  dropPort?: DropPort;
  folderJobsPort?: UploadFolderJobsPort;
  transferPort?: ReturnType<typeof port>;
  freeSpaceBytes?: number;
  /** Without an account the toolbar holds 「退出登录」. */
  withoutAccount?: boolean;
}) {
  let publish!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  const sessionControl = {
    attach: vi.fn((callback: typeof publish) => { publish = callback; return () => undefined; }),
    retryLogout: vi.fn(),
  };
  const totalBytes = 1024 * GB;
  const usedBytes = options.freeSpaceBytes !== undefined ? totalBytes - options.freeSpaceBytes : 128 * GB;
  const transfer = options.transferPort ?? port();
  const view = render(
    <App
      sessionPort={{ startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }}
      sessionControl={sessionControl}
      windowLabel="workspace"
      uploadPort={options.uploadPort}
      dropPort={options.dropPort}
      folderJobsPort={options.folderJobsPort}
      transferPort={transfer}
      accountPort={options.withoutAccount ? undefined : {
        getSecuritySummary: vi.fn().mockResolvedValue({
          accountLabel: session.accountLabel,
          tierLabel: "高级会员",
          passwordSet: true,
          phoneMasked: null,
          emailMasked: null,
          facebookLabel: null,
          integrations: { mcp: null, thirdParty: null, accessTokens: null },
          quota: { storage: { usedBytes, totalBytes }, transfer: null },
          summaryAvailable: true,
        }),
      }}
      drivePort={{
        listDirectory: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
        listFolders: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
      }}
    />,
  );
  act(() => publish({ phase: "authenticated", session }));
  return view;
}

describe("LUP-U3 large folder uploads", () => {
  it("lup_b10_large_drop_over_500_files_opens_confirm_dialog_and_streams_folder_scan", async () => {
    const drop = dropHarness();
    const transfer = port();
    let emitTransfer!: (event: TransferEvent) => void;
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      emitTransfer = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const largeCandidates: UploadCandidate[] = [
      {
        sourceGrantId: "grant-1", kind: "directory", displayName: "示例套图 001",
        relativeDir: "", fileCount: 0, emptyDirectoryCount: 0, totalBytes: 0, scanning: true,
      },
      {
        sourceGrantId: "grant-2", kind: "directory", displayName: "示例套图 002",
        relativeDir: "", fileCount: 0, emptyDirectoryCount: 0, totalBytes: 0, scanning: true,
      },
    ];
    drop.takeDroppedSources.mockResolvedValueOnce({ cancelled: false, candidates: largeCandidates });

    const createdJob = makeJob({
      jobId: "job-1", position: 1, name: "示例套图 001", state: "running",
      filesTotal: 812, bytesTotal: Math.round(424.6 * MB),
    });
    const enqueueUpload = vi.fn().mockResolvedValue({
      requestId: "req-1",
      items: [],
      folders: [createdJob],
      acceptedCount: 1,
      rejectedCount: 0,
      expandedFileCount: 812,
      emptyDirectoryCount: 0,
    });

    mountApp({
      dropPort: drop.dropPort,
      transferPort: transfer,
      uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
      folderJobsPort: makeFolderPort(makeFolders([])),
    });

    await screen.findByRole("heading", { name: "全部文件" });
    drop.dropped({ dropId: "drop-large-1" });

    // Large drop opens 「确认上传」 instead of enqueueing immediately.
    const dialog = await screen.findByRole("dialog", { name: "确认上传" });
    expect(enqueueUpload).not.toHaveBeenCalled();

    // 「开始上传」 works at once even before folder_scan finishes.
    const startBtn = within(dialog).getByRole("button", { name: "开始上传" });
    expect(startBtn).toBeEnabled();
    expect(within(dialog).getByText(/统计中/)).toBeVisible();

    // Live counts arrive through folder_scan while the dialog is open.
    act(() => {
      emitTransfer({
        kind: "folder_scan",
        sessionId: session.sessionId,
        grantId: "grant-1",
        files: 812,
        bytes: Math.round(424.6 * MB),
        done: true,
      });
    });
    expect(within(dialog).getByText(/已统计 812 个文件/)).toBeVisible();
    expect(within(dialog).getByText("812 个文件 · 424.6 MB")).toBeVisible();

    // KBD-2: Enter confirms the dialog.
    fireEvent.keyDown(dialog, { key: "Enter" });
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
    expect(enqueueUpload).toHaveBeenCalledWith(expect.objectContaining({
      sourceGrantIds: ["grant-1", "grant-2"],
    }));
  });

  it("lup_b26_space_warning_shows_both_numbers_and_allows_starting_all_the_same", () => {
    const onConfirm = vi.fn();
    const candidates: UploadCandidate[] = [
      {
        sourceGrantId: "g-1", kind: "directory", displayName: "套图 A",
        relativeDir: "", fileCount: 800, emptyDirectoryCount: 0, totalBytes: Math.round(125.4 * GB),
      },
    ];
    render(
      <UploadConfirmDialog
        candidates={candidates}
        target={{ id: null, name: "套图" }}
        onPick={vi.fn()}
        onRemove={vi.fn()}
        onClose={vi.fn()}
        onConfirm={onConfirm}
        hidden={false}
        error={null}
        admission={null}
        large
        freeSpaceBytes={Math.round(98.2 * GB)}
      />,
    );
    const dialog = screen.getByRole("dialog", { name: "确认上传" });
    // LUP-B26: warning contains BOTH the upload size and the remaining free space.
    expect(within(dialog).getByText(/本次共 125\.40 GB，云盘剩余 98\.20 GB/)).toBeVisible();
    // User may start all the same.
    const startBtn = within(dialog).getByRole("button", { name: "开始上传" });
    expect(startBtn).toBeEnabled();
    fireEvent.click(startBtn);
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  it("lup_b30_folder_rows_render_states_actions_and_paginated_failure_list", async () => {
    const user = userEvent.setup();
    const transferPort = port();
    const singleUpload = {
      ...task("running"),
      transferId: "single-up-1",
      queueKind: "upload" as const,
      name: "单文件.jpg",
      transferredBytes: 100,
      totalBytes: 200,
    };
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0, singleUpload) });
      return vi.fn();
    });

    const jobs: UploadFolderJob[] = [
      makeJob({ jobId: "job-done", position: 1, name: "示例套图 010", state: "done", filesTotal: 812, filesDone: 812 }),
      makeJob({ jobId: "job-fail", position: 2, name: "示例套图 011", state: "done", filesTotal: 800, filesDone: 797, filesFailed: 3 }),
      makeJob({ jobId: "job-run", position: 3, name: "示例套图 012", state: "running", filesTotal: 790, filesDone: 356, speedBps: Math.round(6.2 * MB) }),
    ];
    const failureItems: UploadFolderFailure[] = Array.from({ length: 105 }, (_, i) => ({
      taskId: `ft-${i + 1}`,
      relativePath: `img_${String(i + 1).padStart(4, "0")}.jpg`,
      reason: i === 0 ? "missing_after_retry" : "source_unreadable",
    }));
    const folderPort = makeFolderPort(
      makeFolders(jobs),
      { "job-fail": failureItems },
    );
    const onOpenUploadFolder = vi.fn();

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onOpenUploadFolder={onOpenUploadFolder}
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    // Folder jobs appear ABOVE single uploads in LUP-B35 order (running -> failed -> done).
    await screen.findByText("示例套图 010");
    const options = screen.getAllByRole("option");
    expect(options[0]).toHaveTextContent("示例套图 012");
    expect(options[1]).toHaveTextContent("示例套图 011");
    expect(options[2]).toHaveTextContent("示例套图 010");
    expect(options[3]).toHaveTextContent("单文件.jpg");

    // Finished row offers 「打开文件夹」.
    await user.click(screen.getByRole("button", { name: "打开文件夹" }));
    expect(onOpenUploadFolder).toHaveBeenCalledWith("folder-target", "示例套图 010");

    // Before opening files, the row has 「重试」.
    expect(screen.getByRole("button", { name: "重试" })).toBeVisible();

    // Open folder files page: a folder with failures opens at 「失败」, no duplicate folder name in summary, single 「重试」.
    await user.click(screen.getByRole("button", { name: "查看文件 示例套图 011" }));
    expect(await screen.findByRole("heading", { name: "示例套图 011" })).toBeVisible();
    const summary = screen.getByRole("region", { name: "文件夹上传总览" });
    expect(within(summary).queryByText(/示例套图 011/)).toBeNull();
    expect(screen.getByRole("button", { name: /失败\s*105/ })).toHaveAttribute("aria-pressed", "true");
    const fileList = await screen.findByRole("list", { name: /示例套图 011/ });
    await waitFor(() => expect(within(fileList).getAllByRole("listitem").length).toBeGreaterThan(0));
    expect(within(fileList).getByText("校验时未在云端找到")).toBeVisible();
    expect(screen.getAllByRole("button", { name: "重试" })).toHaveLength(1);
    // All 105 failed files are reachable through the virtual window query.
    const tailPage = await folderPort.listUploadFolderFiles!({
      expectedSessionId: "session-1",
      jobId: "job-fail",
      filter: "failed",
      offset: 100,
      limit: 40,
      fresh: false,
    });
    expect(tailPage.total).toBe(105);
    expect(tailPage.items).toHaveLength(5);

    // Return to list before checking list filter chips.
    await user.click(screen.getByRole("button", { name: "返回" }));
    await screen.findByText("示例套图 010");

    // Filter chips 全部, 未完成, 已完成, 失败 count jobs too.
    await user.click(screen.getByRole("button", { name: /^失败$/ }));
    expect(screen.getAllByRole("option")).toHaveLength(1);
    expect(screen.getByRole("option")).toHaveTextContent("示例套图 011");

    await user.click(screen.getByRole("button", { name: /^已完成$/ }));
    expect(screen.getAllByRole("option")).toHaveLength(1);
    expect(screen.getByRole("option")).toHaveTextContent("示例套图 010");

    await user.click(screen.getByRole("button", { name: /^未完成$/ }));
    expect(screen.getAllByRole("option")).toHaveLength(2);
    expect(screen.getAllByRole("option")[0]).toHaveTextContent("示例套图 012");
    expect(screen.getAllByRole("option")[1]).toHaveTextContent("单文件.jpg");
  });

  it("lup_b31_summary_shows_folders_files_speed_eta_and_all_done_clear", async () => {
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const jobs: UploadFolderJob[] = [
      makeJob({ jobId: "j1", position: 1, name: "套图 1", state: "running", filesTotal: 800, filesDone: 200, speedBps: Math.round(6.2 * MB) }),
    ];
    const folderPort = makeFolderPort(makeFolders(jobs, {
      total: {
        foldersTotal: 300, foldersDone: 11, filesTotal: 240_000, filesDone: 9_640, filesFailed: 0,
        bytesTotal: Math.round(125 * GB), bytesDone: Math.round(5 * GB),
        speedBps: Math.round(6.2 * MB), secondsLeft: null,
      },
    }));

    const { rerender } = render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        hubFolderJobs={jobs}
        hubUploadPace={EMPTY_UPLOAD_PACE}
        hubUploadFolderTotal={{
          foldersTotal: 300, foldersDone: 11, filesTotal: 240_000, filesDone: 9_640, filesFailed: 0,
          bytesTotal: Math.round(125 * GB), bytesDone: Math.round(5 * GB),
          speedBps: Math.round(6.2 * MB), secondsLeft: null,
        }}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    const summary = screen.getByRole("region", { name: "上传总览" });
    expect(within(summary).getByText("第 12 / 300 个文件夹 · 9,640 / 240,000 个文件")).toBeVisible();
    expect(within(summary).getByText("6.2 MB/s")).toBeVisible();
    // ETA hidden when secondsLeft is null (before 1 min has passed).
    expect(within(summary).queryByText(/约剩/)).toBeNull();
    expect(within(summary).getByRole("button", { name: "全部暂停" })).toBeVisible();

    // Once secondsLeft arrives, ETA renders alongside speed.
    rerender(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        hubFolderJobs={jobs}
        hubUploadPace={EMPTY_UPLOAD_PACE}
        hubUploadFolderTotal={{
          foldersTotal: 300, foldersDone: 11, filesTotal: 240_000, filesDone: 9_640, filesFailed: 0,
          bytesTotal: Math.round(125 * GB), bytesDone: Math.round(5 * GB),
          speedBps: Math.round(6.2 * MB), secondsLeft: 22_800,
        }}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    expect(within(summary).getByText("6.2 MB/s · 约剩 6 小时 20 分")).toBeVisible();

    // All-done mode shows completion summary and 「清除已完成」.
    const doneJobs = [makeJob({ jobId: "j1", position: 1, name: "套图 1", state: "done", filesTotal: 800, filesDone: 800 })];
    rerender(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        hubFolderJobs={doneJobs}
        hubUploadPace={EMPTY_UPLOAD_PACE}
        hubUploadFolderTotal={{
          foldersTotal: 300, foldersDone: 300, filesTotal: 240_000, filesDone: 239_997, filesFailed: 3,
          bytesTotal: Math.round(125 * GB), bytesDone: Math.round(125 * GB),
          speedBps: 0, secondsLeft: null,
        }}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    expect(within(summary).getByText("已完成 · 300 个文件夹 · 239,997 个文件 · 3 个没有上传")).toBeVisible();
    expect(within(summary).getByRole("button", { name: "清除已完成" })).toBeVisible();
  });

  it("lup_b32_closed_gate_shows_one_line_with_live_countdown_and_resume", () => {
    vi.useFakeTimers();
    let nowMs = 1_766_700_000_000;
    const now = () => new Date(nowMs);
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const jobs = [makeJob({ jobId: "j1", position: 1, name: "示例套图 012", state: "running", filesTotal: 790, filesDone: 356 })];
    const slowedPace: UploadPace = { state: "closed", reason: "slowed", resumesAtMs: nowMs + 118_000 };
    const folderPort = makeFolderPort(makeFolders(jobs, { pace: slowedPace }));

    const { rerender } = render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        hubFolderJobs={jobs}
        hubUploadPace={slowedPace}
        hubUploadFolderTotal={computeFolderTotal(jobs)}
        queueKind="upload"
        canUpload
        now={now}
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    const summary = screen.getByRole("region", { name: "上传总览" });
    expect(within(summary).getByText("服务器要求放慢速度，1:58 后自动继续")).toBeVisible();
    // 「全部暂停」 stays visible while slowed (something can still be sent).
    expect(within(summary).getByRole("button", { name: "全部暂停" })).toBeVisible();
    // Row does NOT show an error; it quietly shows 已暂停片刻.
    expect(screen.getByText("已暂停片刻")).toBeVisible();

    // Countdown ticks down on the page from resumesAtMs.
    act(() => {
      nowMs += 3_000;
      vi.advanceTimersByTime(3_000);
    });
    expect(within(summary).getByText("服务器要求放慢速度，1:55 后自动继续")).toBeVisible();

    // Network offline: one warning line, 「全部暂停」 still visible.
    const offlinePace: UploadPace = { state: "closed", reason: "network", resumesAtMs: null };
    rerender(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        hubFolderJobs={jobs}
        hubUploadPace={offlinePace}
        hubUploadFolderTotal={computeFolderTotal(jobs)}
        queueKind="upload"
        canUpload
        now={now}
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    expect(within(summary).getByText("网络中断，恢复后自动继续")).toBeVisible();
    expect(within(summary).getByRole("button", { name: "全部暂停" })).toBeVisible();
    expect(screen.getByText("等待网络")).toBeVisible();

    // Drive full: one line with 「继续」; clicking it calls resume with empty jobIds.
    const fullJobs = [makeJob({ jobId: "j1", position: 1, name: "示例套图 236", state: "stopped", reason: "space", filesTotal: 790, filesDone: 124 })];
    const fullPace: UploadPace = { state: "closed", reason: "space", resumesAtMs: null };
    rerender(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        hubFolderJobs={fullJobs}
        hubUploadPace={fullPace}
        hubUploadFolderTotal={{
          foldersTotal: 300, foldersDone: 235, filesTotal: 240_000, filesDone: 188_200, filesFailed: 0,
          bytesTotal: Math.round(125 * GB), bytesDone: Math.round(98 * GB), speedBps: 0, secondsLeft: null,
        }}
        queueKind="upload"
        canUpload
        now={now}
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    expect(within(summary).getByText(/云盘空间不足，已停下/)).toBeVisible();
    fireEvent.click(within(summary).getByRole("button", { name: "继续" }));
    expect(folderPort.controlUploadFolders).toHaveBeenCalledWith({
      expectedSessionId: "session-1",
      jobIds: [],
      action: "resume",
    });
  });

  it("lup_b33_delta_updates_and_2000_jobs_virtualize_cleanly", () => {
    const transferPort = port();
    let emitEvent!: (event: TransferEvent) => void;
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      emitEvent = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const twoThousand: UploadFolderJob[] = Array.from({ length: 2000 }, (_, idx) =>
      makeJob({
        jobId: `j-${idx + 1}`,
        position: idx + 1,
        name: `大批量目录 ${String(idx + 1).padStart(4, "0")}`,
        state: idx === 0 ? "running" : "waiting",
        filesTotal: 800,
        filesDone: idx === 0 ? 10 : 0,
      }),
    );

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    // Push all 2 000 jobs via a `folders` delta event.
    act(() => {
      emitEvent({
        kind: "folders",
        sessionId: "session-1",
        revision: 1,
        changed: twoThousand,
        removed: [],
        total: computeFolderTotal(twoThousand),
      });
    });

    // Windowed list keeps DOM rows bounded instead of mounting all 2 000.
    const mountedOptions = screen.getAllByRole("option");
    expect(mountedOptions.length).toBeGreaterThan(0);
    expect(mountedOptions.length).toBeLessThan(80);
    expect(mountedOptions[0]).toHaveTextContent("大批量目录 0001");

    // Incremental `folders` delta updates only the changed job.
    act(() => {
      emitEvent({
        kind: "folders",
        sessionId: "session-1",
        revision: 2,
        changed: [{ ...twoThousand[0]!, filesDone: 450, speedBps: Math.round(5 * MB) }],
        removed: [],
        total: computeFolderTotal([{ ...twoThousand[0]!, filesDone: 450, speedBps: Math.round(5 * MB) }, ...twoThousand.slice(1)]),
      });
    });
    expect(screen.getByText("450 / 800")).toBeVisible();
  });

  it("lup_b34_bubble_and_hub_count_each_folder_job_as_one_row", async () => {
    const transfer = port();
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs: UploadFolderJob[] = [
      makeJob({ jobId: "j-active-1", position: 1, name: "套图甲", state: "running", filesTotal: 800, filesDone: 400 }),
      makeJob({ jobId: "j-active-2", position: 2, name: "套图乙", state: "waiting", filesTotal: 800, filesDone: 0 }),
      makeJob({ jobId: "j-done-1", position: 3, name: "套图丙", state: "done", filesTotal: 800, filesDone: 800, completedAtMs: 1_766_700_050_000 }),
    ];
    mountApp({
      transferPort: transfer,
      uploadPort: { pickUploadSources: vi.fn(), enqueueUpload: vi.fn() },
      folderJobsPort: makeFolderPort(makeFolders(jobs)),
    });

    // Two active jobs (1 600 files total) count as 2 in the floating bubble badge, never 1 600.
    const ball = await screen.findByRole("button", { name: "云下载，2 个活动任务" });
    expect(ball).toBeVisible();
    fireEvent.pointerEnter(ball, { pointerType: "mouse" });
    const panel = await screen.findByRole("region", { name: "传输摘要" });
    expect(within(panel).getByText("套图甲")).toBeVisible();
    expect(within(panel).getByText("套图乙")).toBeVisible();
    expect(within(panel).getByText("50%")).toBeVisible();
  });

  it("b_r2_logout_names_a_paused_folder_that_still_sends", async () => {
    const jobs = [
      makeJob({ jobId: "j1", position: 1, name: "仍在发送", state: "paused", sending: true }),
      makeJob({ jobId: "j2", position: 2, name: "已经停下", state: "paused" }),
    ];
    const transfer = port();
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const folderPort = makeFolderPort(makeFolders(jobs));
    mountApp({ transferPort: transfer, folderJobsPort: folderPort, withoutAccount: true,
      uploadPort: { pickUploadSources: vi.fn(), enqueueUpload: vi.fn() } });
    await screen.findByRole("heading", { name: "全部文件" });
    await waitFor(() => expect(folderPort.getUploadFolders).toHaveBeenCalled());
    await act(async () => {});
    fireEvent.click(screen.getByRole("button", { name: "退出登录" }));
    expect(await screen.findByText("退出后将暂停 1 个本地传输。云下载任务不受影响。")).toBeVisible();
  });

  it("lup_ux01_folder_controls_update_same_frame_and_rollback_with_error_on_failure", async () => {
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs = [
      makeJob({ jobId: "j1", position: 1, name: "套图回滚", state: "running", filesTotal: 800, filesDone: 100, speedBps: Math.round(4 * MB) }),
    ];
    const pendingControl = deferred<UploadFolders>();
    const folderPort = makeFolderPort(makeFolders(jobs));
    vi.mocked(folderPort.controlUploadFolders).mockReturnValueOnce(pendingControl.promise);

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    const pauseBtn = await screen.findByRole("button", { name: "暂停 套图回滚" });
    fireEvent.click(pauseBtn);

    // Same frame (before the port settles): row flips to paused and shows 「继续」.
    expect(screen.getByText("已暂停")).toBeVisible();
    expect(screen.getByRole("button", { name: "继续 套图回滚" })).toBeVisible();

    // Port rejects -> rolls back to running with an in-page error notice.
    await act(async () => {
      pendingControl.reject({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" });
    });
    expect(await screen.findByRole("button", { name: "暂停 套图回滚" })).toBeVisible();
    expect(screen.getByText(/本地存储写入失败|存储/)).toBeVisible();
  });

  it("lup_wire_parses_stream_events_and_rejects_malformed_payloads", () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "A", state: "running" });
    expect(parseUploadFolderStreamEvent({
      kind: "folders",
      sessionId: "s1",
      revision: 1,
      changed: [job],
      removed: ["j2"],
      total: computeFolderTotal([job]),
    })).toMatchObject({ kind: "folders", sessionId: "s1", revision: 1, removed: ["j2"] });

    expect(parseUploadFolderStreamEvent({
      kind: "pace",
      sessionId: "s1",
      revision: 2,
      pace: { state: "closed", reason: "slowed", resumesAtMs: 12345 },
    })).toEqual({
      kind: "pace",
      sessionId: "s1",
      revision: 2,
      pace: { state: "closed", reason: "slowed", resumesAtMs: 12345 },
    });

    expect(parseUploadFolderStreamEvent({
      kind: "folder_scan",
      sessionId: "s1",
      grantId: "g1",
      files: 501,
      bytes: 1024,
      done: false,
    })).toEqual({
      kind: "folder_scan",
      sessionId: "s1",
      grantId: "g1",
      files: 501,
      bytes: 1024,
      done: false,
    });

    // Malformed payloads (including missing revision on folders/pace) are rejected cleanly.
    expect(parseUploadFolderStreamEvent({ kind: "folders", sessionId: "s1", changed: [], removed: [], total: computeFolderTotal([]) })).toBeNull();
    expect(parseUploadFolderStreamEvent({ kind: "pace", sessionId: "s1", pace: { state: "open", reason: null, resumesAtMs: null } })).toBeNull();
    expect(parseUploadFolderStreamEvent({ kind: "pace", sessionId: "s1", revision: 1, pace: { state: "bogus" } })).toBeNull();
    expect(parseUploadFolderStreamEvent({ kind: "folder_scan", sessionId: "s1", grantId: "", files: -1, bytes: 0, done: false })).toBeNull();
  });

  it("lup_b35_all_filter_order_stable_and_2000_jobs_within_budget", () => {
    const mixed: UploadFolderJob[] = [
      makeJob({ jobId: "done-old", position: 1, name: "完成旧", state: "done", completedAtMs: 1_000 }),
      makeJob({ jobId: "wait-2", position: 4, name: "等待2", state: "waiting" }),
      makeJob({ jobId: "done-new", position: 2, name: "完成新", state: "done", completedAtMs: 3_000 }),
      makeJob({ jobId: "failed-done", position: 3, name: "失败完", state: "done", filesFailed: 2, completedAtMs: 2_000 }),
      makeJob({ jobId: "paused-1", position: 5, name: "暂停1", state: "paused" }),
      makeJob({ jobId: "running-1", position: 6, name: "上传中", state: "running", filesDone: 10 }),
      makeJob({ jobId: "wait-1", position: 2, name: "等待1", state: "waiting" }),
      makeJob({ jobId: "stopped-fail", position: 7, name: "目标删", state: "stopped", reason: "target_deleted" }),
    ];

    const ordered = sortFolderJobs(mixed).map((j) => j.jobId);
    expect(ordered).toEqual([
      "running-1",
      "failed-done",
      "stopped-fail",
      "wait-1",
      "wait-2",
      "paused-1",
      "done-new",
      "done-old",
    ]);

    // Stability: progress change while still running does not move any row.
    const progressed = mixed.map((j) => j.jobId === "running-1" ? { ...j, filesDone: 700, speedBps: 9_000_000 } : j);
    expect(sortFolderJobs(progressed).map((j) => j.jobId)).toEqual(ordered);

    // LC-75: each drop numbers its folders from 0; the later drop comes after the earlier one.
    const drops = (state: "waiting" | "done") => sortFolderJobs([
      makeJob({ jobId: "b0", position: 0, name: "b0", state, createdAtMs: 2_000, completedAtMs: 9_000 }),
      makeJob({ jobId: "a1", position: 1, name: "a1", state, createdAtMs: 1_000, completedAtMs: 9_000 }),
      makeJob({ jobId: "b1", position: 1, name: "b1", state, createdAtMs: 2_000, completedAtMs: 9_000 }),
      makeJob({ jobId: "a0", position: 0, name: "a0", state, createdAtMs: 1_000, completedAtMs: 9_000 }),
    ]).map((j) => j.jobId);
    expect(drops("waiting")).toEqual(["a0", "a1", "b0", "b1"]);
    expect(drops("done")).toEqual(["b1", "b0", "a1", "a0"]);

    // 2 000 jobs time budget (best of 5 after warm run, same pattern as OPT-P01).
    const twoThousand: UploadFolderJob[] = Array.from({ length: 2_000 }, (_, idx) => {
      if (idx === 1_234) return makeJob({ jobId: `j-${idx}`, position: idx + 1, name: `R${idx}`, state: "running" });
      if (idx === 500) return makeJob({ jobId: `j-${idx}`, position: idx + 1, name: `F${idx}`, state: "done", filesFailed: 4, completedAtMs: 500_000 });
      if (idx < 800) return makeJob({ jobId: `j-${idx}`, position: idx + 1, name: `D${idx}`, state: "done", completedAtMs: 1_000_000 + idx });
      return makeJob({ jobId: `j-${idx}`, position: idx + 1, name: `W${idx}`, state: "waiting" });
    });
    const warm = sortFolderJobs(twoThousand);
    expect(warm[0]!.jobId).toBe("j-1234");
    expect(warm[1]!.jobId).toBe("j-500");
    expect(warm[2]!.jobId).toBe("j-800");
    expect(warm[warm.length - 1]!.jobId).toBe("j-0");

    let best = Infinity;
    for (let run = 0; run < 5; run += 1) {
      const started = performance.now();
      sortFolderJobs(twoThousand);
      best = Math.min(best, performance.now() - started);
    }
    expect(best).toBeLessThan(16);
  });

  it("lup_b36_f1_stale_snapshot_and_control_answer_never_overwrite_newer_stream_state", async () => {
    const transferPort = port();
    let emitEvent!: (event: TransferEvent) => void;
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      emitEvent = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const jobX = makeJob({ jobId: "job-x", position: 1, name: "已取消目录 X", state: "running" });
    const jobY = makeJob({ jobId: "job-y", position: 2, name: "仍在排队目录 Y", state: "waiting" });
    const initialSnapshot = deferred<UploadFolders>();
    const resyncSnapshot = deferred<UploadFolders>();
    const controlAnswer = deferred<UploadFolders>();

    const folderPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn()
        .mockReturnValueOnce(initialSnapshot.promise)
        .mockReturnValueOnce(resyncSnapshot.promise),
      controlUploadFolders: vi.fn().mockReturnValueOnce(controlAnswer.promise),
      listUploadFolderFailures: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
    };

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    // Sequence (F1): stream event rev 5 removes job X BEFORE initial snapshot rev 4 resolves.
    act(() => {
      emitEvent({
        kind: "folders",
        sessionId: "session-1",
        revision: 5,
        changed: [],
        removed: ["job-x"],
        total: computeFolderTotal([jobY]),
      });
    });
    // Initial snapshot rev 4 arrives late: MUST be dropped so job X does not resurrect.
    await act(async () => {
      initialSnapshot.resolve(makeFolders([jobX, jobY], { revision: 4 }));
    });
    expect(screen.queryByText("已取消目录 X")).toBeNull();

    // Resync snapshot rev 5 resolves with job Y only.
    await act(async () => {
      resyncSnapshot.resolve(makeFolders([jobY], { revision: 5 }));
    });
    expect(screen.getByText("仍在排队目录 Y")).toBeVisible();
    expect(screen.queryByText("已取消目录 X")).toBeNull();

    // Control answer rev 5 resolves AFTER a newer pace rev 6 closed the gate: gate MUST stay closed.
    fireEvent.click(screen.getByRole("button", { name: "暂停 仍在排队目录 Y" }));
    act(() => {
      emitEvent({
        kind: "pace",
        sessionId: "session-1",
        revision: 6,
        pace: { state: "closed", reason: "slowed", resumesAtMs: Date.now() + 90_000 },
      });
    });
    await act(async () => {
      controlAnswer.resolve(makeFolders([{ ...jobY, state: "paused" }], { revision: 5, pace: EMPTY_UPLOAD_PACE }));
    });
    expect(screen.getByText(/服务器要求放慢速度/)).toBeVisible();
  });

  it("lup_b36_f7_revision_gap_and_resync_required_refetch_folder_snapshot", async () => {
    const transfer = port();
    let emitEvent!: (event: TransferEvent) => void;
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      emitEvent = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(1) });
      return vi.fn();
    });
    vi.mocked(transfer.getSnapshot).mockResolvedValue(snapshot(2));

    const jobA = makeJob({ jobId: "job-a", position: 1, name: "目录 A", state: "running" });
    const jobB = makeJob({ jobId: "job-b", position: 2, name: "目录 B", state: "waiting" });
    const jobC = makeJob({ jobId: "job-c", position: 3, name: "目录 C", state: "waiting" });
    const folderPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn()
        .mockResolvedValueOnce(makeFolders([jobA], { revision: 1 }))
        .mockResolvedValueOnce(makeFolders([jobB], { revision: 4 }))
        .mockResolvedValueOnce(makeFolders([jobC], { revision: 5 })),
      controlUploadFolders: vi.fn().mockResolvedValue(makeFolders([], { revision: 5 })),
      listUploadFolderFailures: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
    };

    mountApp({
      transferPort: transfer,
      uploadPort: { pickUploadSources: vi.fn(), enqueueUpload: vi.fn() },
      folderJobsPort: folderPort,
    });
    await waitFor(() => expect(folderPort.getUploadFolders).toHaveBeenCalledTimes(1));

    // Gap: revision jumps from 1 -> 4 (missed 2, 3) => triggers one folder snapshot fetch.
    act(() => {
      emitEvent({
        kind: "folders",
        sessionId: session.sessionId,
        revision: 4,
        changed: [jobB],
        removed: ["job-a"],
        total: computeFolderTotal([jobB]),
      });
    });
    await waitFor(() => expect(folderPort.getUploadFolders).toHaveBeenCalledTimes(2));

    // F7: resync_required through createQueueHub also refreshes folder state.
    act(() => {
      emitEvent({ kind: "resync_required", sessionId: session.sessionId, revision: 2 });
    });
    await waitFor(() => expect(folderPort.getUploadFolders).toHaveBeenCalledTimes(3));
  });

  it("lup_f2_windowed_math_preserves_total_height_and_only_one_failure_panel_opens", async () => {
    const count = 300;
    const rowHeight = 56;
    const expandedIndex = 150;
    const panelHeight = 3_300;
    const expectedTotal = count * rowHeight + panelHeight;

    for (const top of [0, 3_000, 150 * 56, 150 * 56 + 1_500, 150 * 56 + panelHeight + 500, expectedTotal - 800]) {
      const slice = windowedSliceForBounds(top, 800, count, rowHeight, expandedIndex, panelHeight);
      const inSlice = expandedIndex >= slice.start && expandedIndex < slice.end;
      const renderedHeight = slice.paddingTop + (slice.end - slice.start) * rowHeight + (inSlice ? panelHeight : 0) + slice.paddingBottom;
      expect(renderedHeight).toBe(expectedTotal);
    }

    // While scrolled into the middle of the panel, row 150 stays inside the rendered slice.
    const midPanelSlice = windowedSliceForBounds(150 * 56 + 1_500, 800, count, rowHeight, expandedIndex, panelHeight);
    expect(midPanelSlice.start).toBeLessThanOrEqual(expandedIndex);
    expect(midPanelSlice.end).toBeGreaterThan(expandedIndex);

    // scrollToIndex offsets past the expanded row include panelHeight.
    expect(rowOffsetInWindowedList(150, rowHeight, expandedIndex, panelHeight)).toBe(150 * 56);
    expect(rowOffsetInWindowedList(151, rowHeight, expandedIndex, panelHeight)).toBe(151 * 56 + panelHeight);
    expect(rowOffsetInWindowedList(299, rowHeight, expandedIndex, panelHeight)).toBe(299 * 56 + panelHeight);

    // At most one failure list is open at a time in the UI.
    const user = userEvent.setup();
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs = [
      makeJob({ jobId: "f1", position: 1, name: "失败目录一", state: "done", filesFailed: 2 }),
      makeJob({ jobId: "f2", position: 2, name: "失败目录二", state: "done", filesFailed: 2 }),
    ];
    const folderPort = makeFolderPort(makeFolders(jobs), {
      f1: [{ taskId: "a1", relativePath: "a.jpg", reason: "source_missing" }],
      f2: [{ taskId: "b1", relativePath: "b.jpg", reason: "source_unreadable" }],
    });

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    await screen.findByText("失败目录一");
    await user.click(screen.getByRole("button", { name: "查看文件 失败目录一" }));
    expect(await screen.findByRole("heading", { name: "失败目录一" })).toBeVisible();
    expect(screen.queryByRole("heading", { name: "失败目录二" })).toBeNull();

    await user.click(screen.getByRole("button", { name: "返回" }));
    await screen.findByText("失败目录二");
    await user.click(screen.getByRole("button", { name: "查看文件 失败目录二" }));
    expect(await screen.findByRole("heading", { name: "失败目录二" })).toBeVisible();
    expect(screen.queryByRole("heading", { name: "失败目录一" })).toBeNull();
  });

  it("lup_f3_strict_mode_toggle_fetches_failure_page_once", async () => {
    const user = userEvent.setup();
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs = [makeJob({ jobId: "f1", position: 1, name: "严格模式目录", state: "done", filesFailed: 2 })];
    const folderPort = makeFolderPort(makeFolders(jobs), {
      f1: [{ taskId: "t1", relativePath: "a.jpg", reason: "source_missing" }],
    });

    render(
      <StrictMode>
        <TransfersPage
          sessionId="session-1"
          transferPort={transferPort}
          folderJobsPort={folderPort}
          queueKind="upload"
          canUpload
          onBackToFiles={vi.fn()}
          onSessionChanged={vi.fn()}
        />
      </StrictMode>,
    );

    await screen.findByText("严格模式目录");
    await user.click(screen.getByRole("button", { name: "查看文件 严格模式目录" }));
    await screen.findByText("a.jpg");
    expect(folderPort.listUploadFolderFiles).toHaveBeenCalledTimes(1);
  });

  it("lup_f4_failure_list_dedupes_resets_on_count_change_and_guards_retry_while_loading", async () => {
    const user = userEvent.setup();
    const transferPort = port();
    let emitEvent!: (event: TransferEvent) => void;
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      emitEvent = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const job = makeJob({ jobId: "f1", position: 1, name: "变更失败目录", state: "done", filesFailed: 3 });
    const listUploadFolderFiles = vi.fn()
      .mockResolvedValueOnce({
        sourceReadable: true,
        total: 3,
        counts: { sending: 0, waiting: 0, done: 0, failed: 3 },
        items: [
          { path: "a.jpg", sizeBytes: 1024, state: "failed", bytesDone: 0, speedBps: 0, reason: "source_missing" },
          { path: "b.jpg", sizeBytes: 1024, state: "failed", bytesDone: 0, speedBps: 0, reason: "source_missing" },
          { path: "c.jpg", sizeBytes: 1024, state: "failed", bytesDone: 0, speedBps: 0, reason: "source_unreadable" },
        ],
      })
      // Reload after filesFailed changes to 4 -> error so retry button appears, then deferred retry.
      .mockRejectedValueOnce({ code: "network_failed", messageKey: "upload.network_failed", retry: "manual" });

    const pendingRetry = deferred<{
      sourceReadable: boolean;
      total: number;
      counts: { sending: number; waiting: number; done: number; failed: number };
      items: Array<{ path: string; sizeBytes: number; state: "failed"; bytesDone: number; speedBps: number; reason: string | null }>;
    }>();
    listUploadFolderFiles.mockReturnValueOnce(pendingRetry.promise);

    const folderPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn().mockResolvedValue(makeFolders([job], { revision: 1 })),
      controlUploadFolders: vi.fn().mockResolvedValue(makeFolders([job], { revision: 1 })),
      listUploadFolderFailures: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
      listUploadFolderFiles,
    };

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    await screen.findByText("变更失败目录");
    await user.click(screen.getByRole("button", { name: "查看文件 变更失败目录" }));
    const list = await screen.findByRole("list", { name: /变更失败目录/ });
    await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(3));

    // When filesFailed changes (3 -> 4), the page reloads and shows an error with retry.
    act(() => {
      emitEvent({
        kind: "folders",
        sessionId: "session-1",
        revision: 2,
        changed: [{ ...job, filesFailed: 4 }],
        removed: [],
        total: computeFolderTotal([{ ...job, filesFailed: 4 }]),
      });
    });
    const errorRegion = await screen.findByRole("alert");
    const retryBtn = within(errorRegion).getByRole("button", { name: "重试" });
    fireEvent.click(retryBtn);
    await waitFor(() => expect(listUploadFolderFiles).toHaveBeenCalledTimes(3));

    await act(async () => {
      pendingRetry.resolve({
        sourceReadable: true,
        total: 1,
        counts: { sending: 0, waiting: 0, done: 0, failed: 1 },
        items: [{ path: "d.jpg", sizeBytes: 1024, state: "failed", bytesDone: 0, speedBps: 0, reason: "network_failed" }],
      });
    });
    await waitFor(() => expect(screen.getByText("d.jpg")).toBeVisible());
  });

  it("lup_f5_drop_merges_into_open_confirm_dialog_and_refuses_during_conflict_or_busy", async () => {
    const drop = dropHarness();
    const transfer = port();
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const pickedFile: UploadCandidate = {
      sourceGrantId: "pick-1", kind: "file", displayName: "已选文件.pdf",
      relativeDir: "", fileCount: 1, emptyDirectoryCount: 0, totalBytes: 1024,
    };
    const droppedFolder: UploadCandidate = {
      sourceGrantId: "drop-folder-1", kind: "directory", displayName: "拖入大套图",
      relativeDir: "", fileCount: 600, emptyDirectoryCount: 0, totalBytes: 100 * MB,
    };
    const pickUploadSources = vi.fn().mockResolvedValue({ cancelled: false, candidates: [pickedFile] });
    const pendingEnqueue = deferred<Awaited<ReturnType<UploadPort["enqueueUpload"]>>>();
    const enqueueUpload = vi.fn().mockReturnValue(pendingEnqueue.promise);
    drop.takeDroppedSources
      .mockResolvedValueOnce({ cancelled: false, candidates: [droppedFolder] });

    mountApp({
      dropPort: drop.dropPort,
      transferPort: transfer,
      uploadPort: { pickUploadSources, enqueueUpload },
      folderJobsPort: makeFolderPort(makeFolders([])),
    });

    await screen.findByRole("heading", { name: "全部文件" });
    // Open confirm dialog via pick.
    fireEvent.click(screen.getByRole("button", { name: "上传" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "上传文件" }));
    const dialog = await screen.findByRole("dialog", { name: "确认上传" });
    expect(within(dialog).getByText("已选文件.pdf")).toBeVisible();

    // (a) Drop while confirm dialog is open -> merges into existing draft without losing 已选文件.pdf.
    drop.dropped({ dropId: "drop-merge" });
    expect(await within(dialog).findByText("拖入大套图")).toBeVisible();
    expect(within(dialog).getByText("已选文件.pdf")).toBeVisible();

    // (c) LC-125 R1: Start enqueue closes dialog at once; a drop while it is in flight is accepted separately.
    fireEvent.click(within(dialog).getByRole("button", { name: "开始上传" }));
    expect(screen.queryByRole("dialog", { name: "确认上传" })).toBeNull();
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
    drop.dropped({ dropId: "drop-while-busy" });
    await waitFor(() => expect(drop.takeDroppedSources).toHaveBeenCalledTimes(2));
    expect(enqueueUpload.mock.calls[0]?.[0].sourceGrantIds).not.toContain("drop-while-busy");

    await act(async () => {
      pendingEnqueue.resolve({
        requestId: "r1", items: [], folders: [], acceptedCount: 1, rejectedCount: 0,
        expandedFileCount: 601, emptyDirectoryCount: 0,
      });
    });
  });

  it("lup_f5_drop_during_conflict_dialog_is_refused_with_notice", async () => {
    const drop = dropHarness();
    const transfer = port();
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const pickedFile: UploadCandidate = {
      sourceGrantId: "pick-conflict", kind: "file", displayName: "同名.pdf",
      relativeDir: "", fileCount: 1, emptyDirectoryCount: 0, totalBytes: 2048,
    };
    const pickUploadSources = vi.fn().mockResolvedValue({ cancelled: false, candidates: [pickedFile] });
    const enqueueUpload = vi.fn();

    let publish!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
    render(
      <App
        sessionPort={{ startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }}
        sessionControl={{ attach: (cb) => { publish = cb; return () => undefined; }, retryLogout: vi.fn() }}
        windowLabel="workspace"
        uploadPort={{ pickUploadSources, enqueueUpload }}
        dropPort={drop.dropPort}
        folderJobsPort={makeFolderPort(makeFolders([]))}
        transferPort={transfer}
        drivePort={{
          listDirectory: vi.fn().mockResolvedValue({
            items: [{ id: "e1", name: "同名.pdf", kind: "file", category: "doc", sizeBytes: 10, modifiedAt: null, starred: false }],
            nextCursor: null,
          }),
          listFolders: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
        }}
      />,
    );
    act(() => publish({ phase: "authenticated", session }));
    await screen.findByRole("heading", { name: "全部文件" });

    fireEvent.click(screen.getByRole("button", { name: "上传" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "上传文件" }));
    const confirmDialog = await screen.findByRole("dialog", { name: "确认上传" });
    fireEvent.click(within(confirmDialog).getByRole("button", { name: /开始上传/ }));

    // Conflict dialog opens.
    await screen.findByRole("dialog", { name: "存在同名文件" });
    drop.dropped({ dropId: "drop-during-conflict" });
    expect(drop.takeDroppedSources).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(document.querySelector(".mp-toast-text")).toHaveTextContent(/请先处理当前的同名文件提示/);
    });
  });

  it("lup_f6_and_job_reasons_offer_correct_copy_and_actions_and_never_leak_codes", async () => {
    const user = userEvent.setup();
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const jobs: UploadFolderJob[] = [
      makeJob({ jobId: "j-target", position: 1, name: "目标删目录", state: "stopped", reason: "target_deleted" }),
      makeJob({ jobId: "j-parent", position: 2, name: "上级删目录", state: "stopped", reason: "target_parent_deleted" }),
      makeJob({ jobId: "j-storage", position: 3, name: "库写败目录", state: "stopped", reason: "storage_failed" }),
      makeJob({ jobId: "j-cancelled", position: 4, name: "取消目录", state: "stopped", reason: "cancelled" }),
      makeJob({ jobId: "j-unknown", position: 5, name: "未知因目录", state: "stopped", reason: "brand_new_code_42" }),
    ];
    const folderPort = makeFolderPort(makeFolders(jobs));

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    // F6: target_deleted offers 「继续」 (button + menu) and 「取消」.
    const targetRow = await screen.findByRole("option", { name: /目标删目录/ });
    expect(targetRow).toHaveTextContent("目标文件夹已被删除");
    await user.click(within(targetRow).getByRole("button", { name: "继续 目标删目录" }));
    expect(folderPort.controlUploadFolders).toHaveBeenCalledWith({
      expectedSessionId: "session-1",
      jobIds: ["j-target"],
      action: "resume",
    });

    // target_parent_deleted: exact copy, ONLY 取消 (no 继续, no 重试).
    const parentRow = screen.getByRole("option", { name: /上级删目录/ });
    expect(parentRow).toHaveTextContent("目标文件夹和它的上级都已被删除");
    expect(within(parentRow).getByRole("button", { name: "取消 上级删目录" })).toBeVisible();
    expect(within(parentRow).queryByRole("button", { name: /继续|重试/ })).toBeNull();
    fireEvent.contextMenu(parentRow);
    const parentMenu = await screen.findByRole("menu");
    expect(within(parentMenu).getByRole("menuitem", { name: "取消" })).toBeVisible();
    expect(within(parentMenu).queryByRole("menuitem", { name: /继续|重试/ })).toBeNull();
    fireEvent.keyDown(parentMenu, { key: "Escape" });

    // storage_failed: 「本机数据库写入失败」, offers 「继续」.
    const storageRow = screen.getByRole("option", { name: /库写败目录/ });
    expect(storageRow).toHaveTextContent("本机数据库写入失败");
    expect(within(storageRow).getByRole("button", { name: "继续 库写败目录" })).toBeVisible();

    // cancelled: 「已取消」, only 取消.
    const cancelRow = screen.getByRole("option", { name: /取消目录/ });
    expect(cancelRow).toHaveTextContent("已取消");
    expect(within(cancelRow).queryByRole("button", { name: /继续|重试/ })).toBeNull();

    // Unknown reason: shows general Chinese copy, NEVER the raw code.
    const unknownRow = screen.getByRole("option", { name: /未知因目录/ });
    expect(unknownRow).toHaveTextContent("上传失败");
    expect(unknownRow).not.toHaveTextContent("brand_new_code_42");
  });

  it("lup_f8_focus_moves_to_nearest_surviving_row_when_focused_row_is_removed", async () => {
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs: UploadFolderJob[] = [
      makeJob({ jobId: "j1", position: 1, name: "目录一", state: "waiting" }),
      makeJob({ jobId: "j2", position: 2, name: "目录二", state: "waiting" }),
      makeJob({ jobId: "j3", position: 3, name: "目录三", state: "waiting" }),
    ];
    const folderPort = makeFolderPort(makeFolders(jobs));
    vi.mocked(folderPort.controlUploadFolders).mockResolvedValueOnce(
      makeFolders([jobs[0]!, jobs[2]!], { revision: 1 }),
    );

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    const row2 = await screen.findByRole("option", { name: /目录二/ });
    row2.focus();
    expect(row2).toHaveFocus();
    fireEvent.click(within(row2).getByRole("button", { name: "取消 目录二" }));

    await waitFor(() => {
      const row3 = screen.getByRole("option", { name: /目录三/ });
      expect(row3).toHaveFocus();
    });
  });

  it("lup_f9_bubble_lists_at_most_50_folder_jobs_in_b35_order_with_more_line", async () => {
    const transfer = port();
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs: UploadFolderJob[] = Array.from({ length: 65 }, (_, idx) =>
      makeJob({
        jobId: `j-${idx + 1}`,
        position: idx + 1,
        name: `套图 ${String(idx + 1).padStart(3, "0")}`,
        state: idx === 59 ? "running" : "waiting",
        filesTotal: 800,
        filesDone: idx === 59 ? 200 : 0,
      }),
    );

    mountApp({
      transferPort: transfer,
      uploadPort: { pickUploadSources: vi.fn(), enqueueUpload: vi.fn() },
      folderJobsPort: makeFolderPort(makeFolders(jobs, { revision: 1 })),
    });

    const ball = await screen.findByRole("button", { name: "云下载，65 个活动任务" });
    fireEvent.pointerEnter(ball, { pointerType: "mouse" });
    const panel = await screen.findByRole("region", { name: "传输摘要" });

    // 50 folder rows + 1 "还有 15 个文件夹" line = 51 list items; running job (060) is first per LUP-B35.
    const items = within(panel).getAllByRole("listitem");
    expect(items).toHaveLength(51);
    expect(items[0]).toHaveTextContent("套图 060");
    expect(items[50]).toHaveTextContent("还有 15 个文件夹");
  });

  it("lup_f9_clearing_more_than_50_finished_folders_takes_the_failed_ones_too", async () => {
    const transfer = port();
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs: UploadFolderJob[] = Array.from({ length: 60 }, (_, idx) => makeJob({
      jobId: `j-${idx + 1}`, position: idx + 1, name: `套图 ${idx + 1}`, state: "done", filesTotal: 800,
      filesDone: idx < 2 ? 799 : 800, filesFailed: idx < 2 ? 1 : 0, completedAtMs: 1_000 + idx,
    }));
    const folderPort = makeFolderPort(makeFolders(jobs, { revision: 1 }));
    mountApp({
      transferPort: transfer,
      uploadPort: { pickUploadSources: vi.fn(), enqueueUpload: vi.fn() },
      folderJobsPort: folderPort,
    });

    fireEvent.pointerEnter(await screen.findByRole("button", { name: /^云下载，/ }), { pointerType: "mouse" });
    const panel = await screen.findByRole("region", { name: "传输摘要" });
    fireEvent.click(within(panel).getByRole("tab", { name: "完成" }));
    fireEvent.click(await within(panel).findByRole("button", { name: "清除…" }));
    const dialog = screen.getByRole("dialog", { name: "清除完成任务？" });
    expect(dialog).toHaveTextContent("含 60 条上传任务。");
    fireEvent.click(within(dialog).getByRole("button", { name: "确定" }));

    await waitFor(() => expect(folderPort.controlUploadFolders).toHaveBeenCalledTimes(2));
    const calls = vi.mocked(folderPort.controlUploadFolders).mock.calls.map(([call]) => call);
    expect(calls.map((call) => call.action)).toEqual(["remove", "remove"]);
    expect(calls[0]!.jobIds).toHaveLength(50);
    expect(calls[0]!.jobIds).toEqual(expect.arrayContaining(["j-1", "j-2"]));
    expect(calls[1]!.jobIds).toEqual([]);
  });

  it("lup_f10_quick_second_click_sends_last_wish_after_first_request_settles", async () => {
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const running = makeJob({ jobId: "j1", position: 1, name: "双击目录", state: "running" });
    const firstPause = deferred<UploadFolders>();
    const secondResume = deferred<UploadFolders>();
    const folderPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn().mockResolvedValue(makeFolders([running], { revision: 1 })),
      controlUploadFolders: vi.fn()
        .mockReturnValueOnce(firstPause.promise)
        .mockReturnValueOnce(secondResume.promise),
      listUploadFolderFailures: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
    };

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    fireEvent.click(await screen.findByRole("button", { name: "暂停 双击目录" }));
    expect(folderPort.controlUploadFolders).toHaveBeenCalledTimes(1);

    // Quick second click while pause is still in flight -> optimistic flips, queued to run next.
    fireEvent.click(screen.getByRole("button", { name: "继续 双击目录" }));
    expect(folderPort.controlUploadFolders).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "暂停 双击目录" })).toBeVisible();

    // First request settles -> queued resume automatically fires.
    await act(async () => {
      firstPause.resolve(makeFolders([{ ...running, state: "paused" }], { revision: 2 }));
    });
    await waitFor(() => expect(folderPort.controlUploadFolders).toHaveBeenCalledTimes(2));
    expect(folderPort.controlUploadFolders).toHaveBeenNthCalledWith(2, {
      expectedSessionId: "session-1",
      jobIds: ["j1"],
      action: "resume",
    });

    await act(async () => {
      secondResume.resolve(makeFolders([running], { revision: 3 }));
    });
    expect(screen.getByRole("button", { name: "暂停 双击目录" })).toBeVisible();
  });

  it("lup_f11_countdown_at_zero_shows_resuming_soon", () => {
    const nowMs = 1_766_700_000_000;
    const now = () => new Date(nowMs);
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs = [makeJob({ jobId: "j1", position: 1, name: "倒计时目录", state: "running" })];

    const { rerender } = render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        hubFolderJobs={jobs}
        hubUploadPace={{ state: "closed", reason: "slowed", resumesAtMs: nowMs }}
        hubUploadFolderTotal={computeFolderTotal(jobs)}
        queueKind="upload"
        canUpload
        now={now}
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    expect(screen.getByText("服务器要求放慢速度，即将继续")).toBeVisible();
    expect(screen.queryByText(/0:00/)).toBeNull();

    rerender(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        hubFolderJobs={jobs}
        hubUploadPace={{ state: "closed", reason: "daily", resumesAtMs: nowMs - 2_000 }}
        hubUploadFolderTotal={computeFolderTotal(jobs)}
        queueKind="upload"
        canUpload
        now={now}
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );
    expect(screen.getByText("今日上传任务数已达上限，即将继续")).toBeVisible();
  });

  it("lup_f13_recompletion_after_retry_triggers_quota_refresh_again", async () => {
    vi.useFakeTimers();
    const transfer = port();
    let emitEvent!: (event: TransferEvent) => void;
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      emitEvent = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    const getSecuritySummary = vi.fn().mockResolvedValue({
      accountLabel: session.accountLabel,
      tierLabel: "高级会员",
      passwordSet: true,
      phoneMasked: null,
      emailMasked: null,
      facebookLabel: null,
      integrations: { mcp: null, thirdParty: null, accessTokens: null },
      quota: { storage: { usedBytes: 100 * GB, totalBytes: 1024 * GB }, transfer: null },
      summaryAvailable: true,
    });

    let publish!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
    render(
      <App
        sessionPort={{ startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }}
        sessionControl={{ attach: (cb) => { publish = cb; return () => undefined; }, retryLogout: vi.fn() }}
        windowLabel="workspace"
        uploadPort={{ pickUploadSources: vi.fn(), enqueueUpload: vi.fn() }}
        folderJobsPort={makeFolderPort(makeFolders([], { revision: 0 }))}
        transferPort={transfer}
        accountPort={{ getSecuritySummary }}
        drivePort={{ listDirectory: vi.fn().mockResolvedValue({ items: [], nextCursor: null }) }}
      />,
    );
    act(() => publish({ phase: "authenticated", session }));
    await act(async () => { await Promise.resolve(); });
    const baselineCalls = getSecuritySummary.mock.calls.length;

    const jobDone1 = makeJob({ jobId: "j-retry", position: 1, name: "重试目录", state: "done", filesFailed: 2 });
    const jobWaiting = { ...jobDone1, state: "waiting" as const, filesFailed: 0 };
    const jobDone2 = { ...jobDone1, state: "done" as const, filesFailed: 0 };

    // First completion triggers quota refresh (1000 ms coalesce + 1500 ms storage debounce).
    act(() => {
      emitEvent({ kind: "folders", sessionId: session.sessionId, revision: 1, changed: [jobDone1], removed: [], total: computeFolderTotal([jobDone1]) });
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(3_000); });
    const afterFirst = getSecuritySummary.mock.calls.length;
    expect(afterFirst).toBeGreaterThan(baselineCalls);

    // Job leaves `done` on retry, then finishes again -> triggers quota refresh a SECOND time.
    act(() => {
      emitEvent({ kind: "folders", sessionId: session.sessionId, revision: 2, changed: [jobWaiting], removed: [], total: computeFolderTotal([jobWaiting]) });
      emitEvent({ kind: "folders", sessionId: session.sessionId, revision: 3, changed: [jobDone2], removed: [], total: computeFolderTotal([jobDone2]) });
    });
    // LUP-B17: the quota is read at most once a minute, so the second read waits.
    await act(async () => { await vi.advanceTimersByTimeAsync(3_000); });
    expect(getSecuritySummary.mock.calls.length).toBe(afterFirst);
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(getSecuritySummary.mock.calls.length).toBe(afterFirst + 1);
  });

  it("lup_b17_three_hundred_finished_folders_read_the_quota_once_a_minute", async () => {
    vi.useFakeTimers();
    const transfer = port();
    let emitEvent!: (event: TransferEvent) => void;
    vi.mocked(transfer.subscribe).mockImplementation(({ onEvent }) => {
      emitEvent = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const onUploadCompleted = vi.fn();
    const options = {
      sessionId: "session-1", activeSessionIdRef: { current: "session-1" }, transferPort: transfer,
      canDownload: false, canUpload: true, canListCloud: false, cloudSnapshot: null,
      openSegment: vi.fn(), setContentRevision: vi.fn(), onUploadCompleted,
    };
    const { unmount } = renderHook(() => useTransferHub(options));
    act(() => emitEvent({ kind: "folders", sessionId: "session-1", revision: 0, changed: [], removed: [], total: computeFolderTotal([]) }));
    // One folder every two seconds for ten minutes.
    for (let index = 1; index <= 300; index += 1) {
      const job = makeJob({ jobId: `j${index}`, position: index, name: `套图 ${index}`, state: "done" });
      act(() => {
        emitEvent({ kind: "folders", sessionId: "session-1", revision: index, changed: [job], removed: [], total: computeFolderTotal([job]) });
        vi.advanceTimersByTime(2_000);
      });
    }
    const during = onUploadCompleted.mock.calls.length;
    expect(during).toBeGreaterThanOrEqual(10);
    expect(during).toBeLessThanOrEqual(11);
    // The folders after the last read are not forgotten.
    act(() => { vi.advanceTimersByTime(60_000); });
    expect(onUploadCompleted.mock.calls.length).toBe(during + 1);
    act(() => { vi.advanceTimersByTime(600_000); });
    expect(onUploadCompleted.mock.calls.length).toBe(during + 1);
    unmount();
  });

  it("lup_f14_expanded_failure_panel_is_not_nested_inside_listbox", async () => {
    const user = userEvent.setup();
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs = [
      makeJob({ jobId: "j1", position: 1, name: "失败目录", state: "done", filesFailed: 1 }),
      makeJob({ jobId: "j2", position: 2, name: "排队目录", state: "waiting" }),
    ];
    const folderPort = makeFolderPort(makeFolders(jobs), {
      j1: [{ taskId: "t1", relativePath: "x.jpg", reason: "source_missing" }],
    });

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        folderJobsPort={folderPort}
        queueKind="upload"
        canUpload
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    await screen.findByText("失败目录");
    for (const option of screen.getAllByRole("option")) {
      expect(option.closest('[role="listbox"]')).not.toBeNull();
    }
    await user.click(screen.getByRole("button", { name: "查看文件 失败目录" }));
    const list = await screen.findByRole("list", { name: /失败目录/ });
    expect(list.closest('[role="listbox"]')).toBeNull();
  });

  it("lup_f15_only_files_inside_folders_count_for_500_threshold", () => {
    const looseFiles: UploadCandidate[] = Array.from({ length: 200 }, (_, i) => ({
      sourceGrantId: `file-${i}`, kind: "file", displayName: `f${i}.jpg`,
      relativeDir: "", fileCount: 1, emptyDirectoryCount: 0, totalBytes: 100,
    }));
    const folder400: UploadCandidate = {
      sourceGrantId: "dir-400", kind: "directory", displayName: "套图400",
      relativeDir: "", fileCount: 400, emptyDirectoryCount: 0, totalBytes: 40_000,
    };
    const folder101: UploadCandidate = {
      sourceGrantId: "dir-101", kind: "directory", displayName: "套图101",
      relativeDir: "", fileCount: 101, emptyDirectoryCount: 0, totalBytes: 10_100,
    };
    // 400 inside folder + 200 loose files = 600 total, but only 400 inside folders -> NOT large.
    expect(isLargeFolderDrop([folder400, ...looseFiles])).toBe(false);
    // 400 + 101 = 501 inside folders -> large.
    expect(isLargeFolderDrop([folder400, folder101])).toBe(true);
  });
});
