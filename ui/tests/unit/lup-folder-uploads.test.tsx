// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import {
  EMPTY_UPLOAD_PACE,
  TransfersPage,
  computeFolderTotal,
  parseUploadFolderStreamEvent,
  type TransferEvent,
  type UploadFolderFailure,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolders,
  type UploadPace,
} from "../../src/features/transfers";
import type { DropPort, UploadCandidate, UploadDragPhase, UploadDroppedEvent, UploadPort } from "../../src/features/uploads";
import { UploadConfirmDialog } from "../../src/features/uploads";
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
    speedBps: 0,
    createdAtMs: 1_766_700_000_000 + partial.position * 1000,
    completedAtMs: null,
    ...partial,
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
  };
}

function dropHarness() {
  let onPhase: ((phase: UploadDragPhase) => void) | null = null;
  let onDropped: ((event: UploadDroppedEvent) => void) | null = null;
  const takeDroppedSources = vi.fn().mockResolvedValue({ cancelled: false, candidates: [] });
  const dropPort: DropPort = {
    subscribeUploadDrag(cb) { onPhase = cb; return () => { onPhase = null; }; },
    subscribeUploadDropped(cb) { onDropped = cb; return () => { onDropped = null; }; },
    takeDroppedSources,
  };
  return {
    dropPort,
    takeDroppedSources,
    dropped: (event: UploadDroppedEvent) => act(() => { onPhase?.("leave"); onDropped?.(event); }),
  };
}

function mountApp(options: {
  uploadPort?: UploadPort;
  dropPort?: DropPort;
  folderJobsPort?: UploadFolderJobsPort;
  transferPort?: ReturnType<typeof port>;
  freeSpaceBytes?: number;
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
      accountPort={{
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
      folderJobsPort: makeFolderPort({
        jobs: [],
        pace: EMPTY_UPLOAD_PACE,
        total: computeFolderTotal([]),
      }),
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
        busy={false}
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
      reason: i === 0 ? "source_missing" : "source_unreadable",
    }));
    const folderPort = makeFolderPort(
      { jobs, pace: EMPTY_UPLOAD_PACE, total: computeFolderTotal(jobs) },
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

    // Folder jobs appear ABOVE single uploads.
    await screen.findByText("示例套图 010");
    const options = screen.getAllByRole("option");
    expect(options[0]).toHaveTextContent("示例套图 010");
    expect(options[1]).toHaveTextContent("示例套图 011");
    expect(options[2]).toHaveTextContent("示例套图 012");
    expect(options[3]).toHaveTextContent("单文件.jpg");

    // Finished row offers 「打开文件夹」.
    await user.click(screen.getByRole("button", { name: "打开文件夹" }));
    expect(onOpenUploadFolder).toHaveBeenCalledWith("folder-target", "示例套图 010");

    // Before expanding failures, the row has 「重试」.
    expect(screen.getByRole("button", { name: "重试" })).toBeVisible();

    // Expand failure list: title does NOT repeat folder name; 「重试这 3 个」 replaces row 「重试」.
    await user.click(screen.getByRole("button", { name: "查看失败文件 示例套图 011" }));
    const panel = await screen.findByRole("region", { name: "示例套图 011 失败文件列表" });
    expect(within(panel).getByText("3 个文件没有上传")).toBeVisible();
    expect(within(panel).queryByText(/示例套图 011/)).toBeNull();
    expect(within(panel).getByRole("button", { name: "重试这 3 个" })).toBeVisible();
    // Row 「重试」 is gone while panel is open so there is only ONE retry control.
    expect(screen.queryByRole("button", { name: "重试" })).toBeNull();

    // First page holds 100 rows and offers 「加载更多」 for the remaining 5.
    expect(within(panel).getAllByRole("listitem")).toHaveLength(100);
    expect(within(panel).getByText("文件已被移走")).toBeVisible();
    await user.click(within(panel).getByRole("button", { name: "加载更多" }));
    await waitFor(() => expect(within(panel).getAllByRole("listitem")).toHaveLength(105));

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
    const folderPort = makeFolderPort({
      jobs,
      pace: EMPTY_UPLOAD_PACE,
      total: {
        foldersTotal: 300, foldersDone: 11, filesTotal: 240_000, filesDone: 9_640, filesFailed: 0,
        bytesTotal: Math.round(125 * GB), bytesDone: Math.round(5 * GB),
        speedBps: Math.round(6.2 * MB), secondsLeft: null,
      },
    });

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
    const folderPort = makeFolderPort({ jobs, pace: slowedPace, total: computeFolderTotal(jobs) });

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
      folderJobsPort: makeFolderPort({ jobs, pace: EMPTY_UPLOAD_PACE, total: computeFolderTotal(jobs) }),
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

  it("lup_ux01_folder_controls_update_same_frame_and_rollback_with_error_on_failure", async () => {
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs = [
      makeJob({ jobId: "j1", position: 1, name: "套图回滚", state: "running", filesTotal: 800, filesDone: 100, speedBps: Math.round(4 * MB) }),
    ];
    const pendingControl = deferred<UploadFolders | null>();
    const folderPort = makeFolderPort({ jobs, pace: EMPTY_UPLOAD_PACE, total: computeFolderTotal(jobs) });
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
      changed: [job],
      removed: ["j2"],
      total: computeFolderTotal([job]),
    })).toMatchObject({ kind: "folders", sessionId: "s1", removed: ["j2"] });

    expect(parseUploadFolderStreamEvent({
      kind: "pace",
      sessionId: "s1",
      pace: { state: "closed", reason: "slowed", resumesAtMs: 12345 },
    })).toEqual({
      kind: "pace",
      sessionId: "s1",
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

    // Malformed payloads are rejected cleanly.
    expect(parseUploadFolderStreamEvent({ kind: "pace", sessionId: "s1", pace: { state: "bogus" } })).toBeNull();
    expect(parseUploadFolderStreamEvent({ kind: "folder_scan", sessionId: "s1", grantId: "", files: -1, bytes: 0, done: false })).toBeNull();
  });
});
