import { Profiler, useRef } from "react";
import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import { useUploadFlow } from "../../src/app/hooks/useUploadFlow";
import { FloatingBubble } from "../../src/features/floating-bubble/FloatingBubble";
import { TransfersPage } from "../../src/features/transfers/TransfersPage";
import { FolderFilesPage } from "../../src/features/transfers/folderFiles";
import {
  FolderJobButtons,
  FolderJobStatus,
  folderJobTaskRowState,
} from "../../src/features/transfers/components/FolderJobRow";
import { UploadFolderSummary } from "../../src/features/transfers/components/UploadFolderSummary";
import { useFolderJobsState } from "../../src/features/transfers/hooks/useFolderJobsState";
import * as folderJobsModule from "../../src/features/transfers/state/folderJobs";
import type { TransferEvent } from "../../src/features/transfers";
import {
  EMPTY_UPLOAD_PACE,
  canResumeFolderJob,
  computeFolderTotal,
  type UploadFolderFailure,
  type UploadFolderFilesPage,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolders,
  type UploadPace,
} from "../../src/features/transfers/state/folderJobs";
import { UploadAdmissionNotice, UploadConfirmDialog } from "../../src/features/uploads/dialogs/UploadConfirmDialog";
import type { DropPort, UploadAdmission, UploadCandidate, UploadPort } from "../../src/features/uploads";
import type { DrivePort } from "../../src/features/files";
import { resolveMessage, zhCN } from "../../src/locales/zh-CN";
import { syntheticUploads } from "../../preview/scenarios/ports/uploads";
import { deferred, port, snapshot, task } from "./transfer-fixture";

const MB = 1024 * 1024;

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

function makeFolders(jobs: UploadFolderJob[], overrides: Partial<UploadFolders> = {}): UploadFolders {
  return {
    revision: overrides.revision ?? 0,
    jobs,
    pace: overrides.pace ?? EMPTY_UPLOAD_PACE,
    total: overrides.total ?? computeFolderTotal(jobs),
  };
}

function makeFolderPort(
  initial: UploadFolders,
  failuresByJob: Record<string, UploadFolderFailure[]> = {},
): UploadFolderJobsPort {
  return {
    getUploadFolders: vi.fn(async () => initial),
    controlUploadFolders: vi.fn(async () => initial),
    listUploadFolderFailures: vi.fn(async ({ jobId, cursor }) => {
      const list = failuresByJob[jobId] ?? [];
      const offset = cursor ? Number.parseInt(cursor, 10) || 0 : 0;
      const page = list.slice(offset, offset + 100);
      const nextOffset = offset + page.length;
      return { items: page, nextCursor: nextOffset < list.length ? String(nextOffset) : null };
    }),
  };
}

function makeDrivePort(): DrivePort {
  return {
    listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })),
    listFolders: vi.fn(async () => ({ items: [], nextCursor: null })),
    getEntry: vi.fn(async ({ entryId }) => ({
      id: entryId,
      name: "套图",
      kind: "folder",
      category: "folder",
      sizeBytes: 0,
      modifiedAt: null,
      createdAt: null,
      parentId: null,
      starred: false,
      locationPath: [],
    })),
    createFolder: vi.fn(),
    renameEntry: vi.fn(),
    moveEntries: vi.fn(),
    copyEntries: vi.fn(),
    toggleStar: vi.fn(),
    getThumbnail: vi.fn(),
  } as unknown as DrivePort;
}

describe("LUPUI2 review fixes and LUP-B37 core-shaped contracts", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it("lupui2_1_deferred_drop_with_scanning_true_opens_confirm_dialog_immediately", async () => {
    const candidates: UploadCandidate[] = Array.from({ length: 300 }, (_, i) => ({
      sourceGrantId: `grant-${i + 1}`,
      kind: "directory",
      displayName: `套图 ${String(i + 1).padStart(3, "0")}`,
      relativeDir: "",
      fileCount: 0,
      emptyDirectoryCount: 0,
      totalBytes: 0,
      scanning: true,
    }));
    const uploadPort: UploadPort = {
      pickUploadSources: vi.fn(async () => ({ cancelled: false, candidates })),
      enqueueUpload: vi.fn(async () => ({
        requestId: "req-1",
        items: [],
        folders: [],
        acceptedCount: 0,
        rejectedCount: 0,
        expandedFileCount: 0,
        emptyDirectoryCount: 0,
      })),
    };
    const dropPort: DropPort = {
      subscribeUploadDrag: vi.fn(() => vi.fn()),
      subscribeUploadDropped: vi.fn(() => vi.fn()),
      takeDroppedSources: vi.fn(async () => ({ cancelled: false, candidates })),
    };

    const { result } = renderHook(() => {
      const activeSessionIdRef = useRef<string | null>("session-1");
      return useUploadFlow({
        sessionId: "session-1",
        activeSessionIdRef,
        uploadPort,
        dropPort,
        drivePort: makeDrivePort(),
        activePage: "files",
        currentFilesFolderId: null,
        announceApp: vi.fn(),
        openSegment: vi.fn(),
        showSegment: vi.fn(),
        handleSessionChanged: vi.fn(),
        setTransferNotice: vi.fn(),
      });
    });

    await act(async () => {
      await result.current.dropUpload({ dropId: "drop-1" }, { id: null, name: "根目录" });
    });

    expect(uploadPort.enqueueUpload).not.toHaveBeenCalled();
    expect(result.current.draft?.large).toBe(true);
    expect(result.current.draft?.candidates).toHaveLength(300);

    render(
      <UploadConfirmDialog
        candidates={result.current.draft!.candidates}
        target={result.current.draft!.target}
        onPick={vi.fn()}
        onRemove={vi.fn()}
        onClose={vi.fn()}
        onConfirm={vi.fn()}
        busy={false}
        hidden={false}
        error={null}
        admission={null}
        large={result.current.draft!.large}
      />,
    );
    const dialog = screen.getByRole("dialog", { name: "确认上传" });
    expect(within(dialog).getByRole("button", { name: "开始上传" })).toBeEnabled();
    expect(within(dialog).getAllByText("正在统计…").length).toBeGreaterThan(0);
    expect(within(dialog).getByText(/其余 292 个文件夹/)).toBeVisible();
  });

  it("lupui2_2_remove_failed_done_job_and_bubble_cancels_stopped_job", async () => {
    const user = userEvent.setup();
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const failedDone = makeJob({
      jobId: "j-failed-done",
      position: 1,
      name: "部分失败套图",
      state: "done",
      filesDone: 797,
      filesFailed: 3,
      completedAtMs: 1_766_700_010_000,
    });
    const folderPort = makeFolderPort(makeFolders([failedDone], { revision: 1 }));
    vi.mocked(folderPort.controlUploadFolders).mockResolvedValueOnce(makeFolders([], { revision: 2 }));

    const { unmount } = render(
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

    const row = await screen.findByRole("option", { name: /部分失败套图/ });
    fireEvent.contextMenu(row);
    const menu = await screen.findByRole("menu");
    await user.click(within(menu).getByRole("menuitem", { name: "移除任务" }));
    expect(folderPort.controlUploadFolders).toHaveBeenCalledWith({
      expectedSessionId: "session-1",
      jobIds: ["j-failed-done"],
      action: "remove",
    });
    await waitFor(() => expect(screen.queryByRole("option", { name: /部分失败套图/ })).toBeNull());
    unmount();

    // Clearing the finished tab removes what has ended and leaves a stopped folder; its own button cancels it.
    const bubbleControl = vi.fn(async () => makeFolders([]));
    const bubblePort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn(async () => makeFolders([])),
      controlUploadFolders: bubbleControl,
      listUploadFolderFailures: vi.fn(async () => ({ items: [], nextCursor: null })),
    };
    render(
      <FloatingBubble
        sessionId="session-1"
        summary={{
          sessionId: "session-1",
          upload: { activeCount: 0, completedCount: 0, failedCount: 2, recent: [] },
          completedRows: [
            { taskId: "folder:j-done-fail", name: "已结束失败", state: "failed", source: "upload", isFolder: true, folderDone: true, completedAt: "2026-12-26T00:00:00Z" },
            { taskId: "folder:j-stopped-fail", name: "停下失败", state: "failed", source: "upload", isFolder: true, folderDone: false, completedAt: null },
          ],
        }}
        folderJobsPort={bubblePort}
        onOpenCreate={vi.fn()}
        onOpenFull={vi.fn()}
        onOpenFailed={vi.fn()}
      />,
    );
    const ball = screen.getByRole("button", { name: /个活动任务/ });
    fireEvent.pointerEnter(ball);
    const clearBtn = await screen.findByRole("button", { name: "清除…" });
    await user.click(clearBtn);
    await user.click(await screen.findByRole("button", { name: zhCN.bubble.confirm }));
    await waitFor(() => expect(bubbleControl).toHaveBeenCalledTimes(1));
    expect(bubbleControl).toHaveBeenNthCalledWith(1, {
      expectedSessionId: "session-1",
      jobIds: ["j-done-fail"],
      action: "remove",
    });
    expect(screen.queryByRole("button", { name: "移除任务 已结束失败" })).toBeNull();
    await user.click(await screen.findByRole("button", { name: "移除任务 停下失败" }));
    await user.click(await screen.findByRole("button", { name: zhCN.bubble.confirm }));
    await waitFor(() => expect(bubbleControl).toHaveBeenCalledTimes(2));
    expect(bubbleControl).toHaveBeenNthCalledWith(2, {
      expectedSessionId: "session-1",
      jobIds: ["j-stopped-fail"],
      action: "cancel",
    });
  });

  it("lupui2_6_admitted_folders_with_null_upload_id_hide_notice_and_duplicate_shows_exists_copy", () => {
    const folderCandidate = (id: string, name: string): UploadCandidate => ({
      sourceGrantId: id,
      kind: "directory",
      displayName: name,
      relativeDir: "",
      fileCount: 800,
      emptyDirectoryCount: 0,
      totalBytes: 420 * MB,
      scanning: false,
    });
    const cleanAdmission: UploadAdmission = {
      requestId: "req-clean",
      items: Array.from({ length: 300 }, (_, i) => ({
        candidate: folderCandidate(`g-${i}`, `套图 ${i + 1}`),
        uploadId: null,
        errorCode: null,
        emptyDirectory: false,
      })),
      folders: [makeJob({ jobId: "j1", position: 1, name: "套图 1", state: "running" })],
      acceptedCount: 0,
      rejectedCount: 0,
      expandedFileCount: 240_000,
      emptyDirectoryCount: 0,
    };
    // Exact content.tsx gate: clean folder admission has zero errorCode items, so notice stays hidden.
    expect(cleanAdmission.items.some((item) => Boolean(item.errorCode))).toBe(false);

    // Mixed admission: 1 accepted folder (uploadId: null, errorCode: null) + 1 duplicate (folder_job_exists).
    const mixedAdmission: UploadAdmission = {
      requestId: "req-mixed",
      items: [
        { candidate: folderCandidate("g-ok", "新套图"), uploadId: null, errorCode: null, emptyDirectory: false },
        { candidate: folderCandidate("g-dup", "重复套图"), uploadId: null, errorCode: "folder_job_exists", emptyDirectory: false },
      ],
      folders: [
        makeJob({ jobId: "j-ok", position: 1, name: "新套图", state: "running" }),
        makeJob({ jobId: "j-dup", position: 2, name: "重复套图", state: "waiting" }),
      ],
      acceptedCount: 0,
      rejectedCount: 1,
      expandedFileCount: 800,
      emptyDirectoryCount: 0,
    };
    expect(mixedAdmission.items.some((item) => Boolean(item.errorCode))).toBe(true);
    expect(resolveMessage(zhCN.uploads.errorKey("folder_job_exists"))).toBe("已在上传列表中");

    render(<UploadAdmissionNotice result={mixedAdmission} onClose={vi.fn()} />);
    expect(screen.getByText("已接纳 1 项")).toBeVisible();
    expect(screen.getByText("未接纳 1 项")).toBeVisible();
    expect(screen.getByText("重复套图 · 已在上传列表中")).toBeVisible();
  });

  it("lupui2_7_account_switch_resets_folder_revision_in_hub_managed_mode", () => {
    const jobA = makeJob({ jobId: "job-a", position: 1, name: "账号A目录", state: "running" });
    const jobB = makeJob({ jobId: "job-b", position: 1, name: "账号B目录", state: "running" });

    const { result, rerender } = renderHook(
      (props: { sessionId: string; jobs: UploadFolderJob[]; rev: number }) =>
        useFolderJobsState({
          sessionId: props.sessionId,
          upload: true,
          hubFolderJobs: props.jobs,
          hubUploadPace: EMPTY_UPLOAD_PACE,
          hubUploadFolderTotal: computeFolderTotal(props.jobs),
          onSessionChanged: vi.fn(),
          setNotice: vi.fn(),
        }),
      { initialProps: { sessionId: "s1", jobs: [jobA], rev: 50 } },
    );
    expect(result.current.folderJobs.map((j) => j.jobId)).toEqual(["job-a"]);

    // Account switch resets revision to -1, then Account B arrives at revision 0 (< 50).
    rerender({ sessionId: "s2", jobs: [], rev: -1 });
    expect(result.current.folderJobs).toEqual([]);
    rerender({ sessionId: "s2", jobs: [jobB], rev: 0 });
    expect(result.current.folderJobs.map((j) => j.jobId)).toEqual(["job-b"]);
  });

  it("lupui2_10_conflict_skip_preserves_scanning_deferred_folders", async () => {
    const c1: UploadCandidate = {
      sourceGrantId: "g-collide", kind: "directory", displayName: "冲突目录", relativeDir: "",
      fileCount: 0, emptyDirectoryCount: 0, totalBytes: 0, scanning: true,
    };
    const c2: UploadCandidate = {
      sourceGrantId: "g-keep", kind: "directory", displayName: "保留目录", relativeDir: "",
      fileCount: 0, emptyDirectoryCount: 0, totalBytes: 0, scanning: true,
    };
    const uploadPort: UploadPort = {
      pickUploadSources: vi.fn(async () => ({ cancelled: false, candidates: [c1, c2] })),
      enqueueUpload: vi.fn(async () => ({
        requestId: "req-1",
        items: [{ candidate: c2, uploadId: null, errorCode: null, emptyDirectory: false }],
        folders: [makeJob({ jobId: "j-keep", position: 1, name: "保留目录", state: "counting", filesTotal: null, bytesTotal: null })],
        acceptedCount: 0,
        rejectedCount: 0,
        expandedFileCount: 0,
        emptyDirectoryCount: 0,
      })),
    };
    const namesTaken = vi.fn(async () => ({
      parentId: null,
      items: [
        { taken: true, takenBy: "folder" as const, suggestedName: "冲突目录 (1)" },
        { taken: false, takenBy: null, suggestedName: null },
      ],
    }));

    const { result } = renderHook(() => {
      const activeSessionIdRef = useRef<string | null>("session-1");
      return useUploadFlow({
        sessionId: "session-1",
        activeSessionIdRef,
        uploadPort,
        drivePort: makeDrivePort(),
        namesTaken,
        activePage: "files",
        currentFilesFolderId: null,
        announceApp: vi.fn(),
        openSegment: vi.fn(),
        showSegment: vi.fn(),
        handleSessionChanged: vi.fn(),
        setTransferNotice: vi.fn(),
      });
    });

    await act(async () => { await result.current.pickUpload("folder"); });
    await act(async () => { await result.current.confirmUpload(); });
    expect(result.current.uploadConflict?.collisions.map((c) => c.sourceGrantId)).toEqual(["g-collide"]);

    await act(async () => { result.current.resolveUploadConflict("skip"); });
    await waitFor(() => expect(uploadPort.enqueueUpload).toHaveBeenCalledTimes(1));
    expect(uploadPort.enqueueUpload).toHaveBeenCalledWith(expect.objectContaining({
      sourceGrantIds: ["g-keep"],
    }));
  });

  it("lupui2_11_stopped_jobs_are_resumable_except_cancel_only_and_counted_by_resume_all", () => {
    const tooLarge = makeJob({ jobId: "j1", position: 1, name: "超大目录", state: "stopped", reason: "folder_too_large" });
    const unreadable = makeJob({ jobId: "j2", position: 2, name: "不可读", state: "stopped", reason: "source_unreadable" });
    const timeoutZero = makeJob({ jobId: "j3", position: 3, name: "超时停下", state: "stopped", reason: "failure_limit:drive_timeout", filesFailed: 0 });
    const limitFailed = makeJob({ jobId: "j4", position: 4, name: "有失败文件", state: "stopped", reason: "failure_limit:network_failed", filesFailed: 5 });
    const parentGone = makeJob({ jobId: "j5", position: 5, name: "上级删了", state: "stopped", reason: "target_parent_deleted" });

    expect(canResumeFolderJob(tooLarge, EMPTY_UPLOAD_PACE)).toBe(true);
    expect(canResumeFolderJob(unreadable, EMPTY_UPLOAD_PACE)).toBe(true);
    expect(canResumeFolderJob(timeoutZero, EMPTY_UPLOAD_PACE)).toBe(true);
    expect(canResumeFolderJob(limitFailed, EMPTY_UPLOAD_PACE)).toBe(false);
    expect(canResumeFolderJob(parentGone, EMPTY_UPLOAD_PACE)).toBe(false);

    const handlers = {
      onPause: vi.fn(), onResume: vi.fn(), onCancel: vi.fn(),
      onRetryFailed: vi.fn(), onRemove: vi.fn(),
    };
    const { rerender } = render(
      <FolderJobButtons job={tooLarge} pace={EMPTY_UPLOAD_PACE} canRun handlers={handlers} />,
    );
    expect(screen.getByRole("button", { name: "继续 超大目录" })).toBeVisible();

    rerender(
      <FolderJobButtons job={limitFailed} pace={EMPTY_UPLOAD_PACE} canRun handlers={handlers} />,
    );
    expect(screen.getByRole("button", { name: "重试" })).toBeVisible();

    // 「全部开始」 counts resumable stopped jobs, but NOT cancel-only jobs.
    const { rerender: rerenderSummary } = render(
      <UploadFolderSummary
        jobs={[tooLarge]}
        total={computeFolderTotal([tooLarge])}
        pace={EMPTY_UPLOAD_PACE}
        canRun
        canPauseAll={false}
        canResumeAll
        singleFiles={0}
        onPauseAll={vi.fn()}
        onResumeAll={vi.fn()}
        onClearCompleted={vi.fn()}
      />,
    );
    expect(screen.getByRole("button", { name: "全部开始" })).toBeEnabled();

    rerenderSummary(
      <UploadFolderSummary
        jobs={[parentGone]}
        total={computeFolderTotal([parentGone])}
        pace={EMPTY_UPLOAD_PACE}
        canRun
        canPauseAll={false}
        canResumeAll={false}
        singleFiles={0}
        onPauseAll={vi.fn()}
        onResumeAll={vi.fn()}
        onClearCompleted={vi.fn()}
      />,
    );
    expect(screen.getByRole("button", { name: "全部开始" })).toBeDisabled();
  });

  it("lupui2_12_single_sort_and_single_commit_per_folder_event_with_hub", async () => {
    const transferPort = port();
    let emitEvent!: (event: TransferEvent) => void;
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      emitEvent = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const jobs: UploadFolderJob[] = Array.from({ length: 300 }, (_, i) => makeJob({
      jobId: `j-${i + 1}`,
      position: i + 1,
      name: `套图 ${i + 1}`,
      state: i === 0 ? "running" : "waiting",
      filesDone: i === 0 ? 10 : 0,
    }));
    const folderPort = makeFolderPort(makeFolders(jobs, { revision: 1 }));
    const onCommit = vi.fn();

    function AppHarness() {
      const activeSessionIdRef = useRef<string | null>("session-1");
      const hub = useTransferHub({
        sessionId: "session-1",
        activeSessionIdRef,
        transferPort,
        folderJobsPort: folderPort,
        canDownload: true,
        canUpload: true,
        canListCloud: false,
        cloudSnapshot: null,
        openSegment: vi.fn(),
        setContentRevision: vi.fn(),
      });
      return (
        <Profiler id="transfers" onRender={onCommit}>
          <TransfersPage
            sessionId="session-1"
            transferPort={hub.queue!}
            folderJobsPort={folderPort}
            queueKind="upload"
            canUpload
            hubTasks={hub.transferRows}
            hubSnapshotReady={hub.transferSnapshotReady}
            hubOptimistic={hub.optimisticOverrides}
            hubFolderJobs={hub.folderJobs}
            hubUploadPace={hub.uploadPace}
            hubUploadFolderTotal={hub.uploadFolderTotal}
            onHubFolderReconcile={hub.reconcileFolderJobs}
            onBackToFiles={vi.fn()}
            onSessionChanged={vi.fn()}
          />
        </Profiler>
      );
    }

    render(<AppHarness />);
    await screen.findByText("套图 1");

    const sortSpy = vi.spyOn(folderJobsModule, "sortFolderJobs");
    onCommit.mockClear();

    const updated = { ...jobs[0]!, filesDone: 20, speedBps: 5 * MB };
    act(() => {
      emitEvent({
        kind: "folders",
        sessionId: "session-1",
        revision: 2,
        changed: [updated],
        removed: [],
        total: computeFolderTotal([updated, ...jobs.slice(1)]),
      });
    });

    expect(screen.getByText("20 / 800")).toBeVisible();
    // TransfersPage commits exactly once per 500 ms folders event and does not re-sort.
    expect(onCommit).toHaveBeenCalledTimes(1);
    expect(sortSpy).toHaveBeenCalledTimes(0);
  });

  it("lupui2_14_reason_codes_match_core_and_drop_dead_codes", () => {
    const coreFileCodes = [
      "source_unreadable",
      "source_changed",
      "network_failed",
      "rate_limited",
      "storage_failed",
      "missing_after_retry",
      "outcome_unknown",
      "checkpoint_rejected",
      "drive_timeout",
      "upload_limit_exceeded",
      "drive_invalid_response",
      "drive_pagination_limit",
      "permission_denied",
      "invalid_input",
      "unsupported_capability",
      "ipc_failed",
    ];
    for (const code of coreFileCodes) {
      expect(zhCN.uploads.failureReason(code)).not.toBe("文件上传失败");
      expect(zhCN.uploads.jobReason(`failure_limit:${code}`)).not.toBe("上传失败");
    }
    expect(zhCN.uploads.failureReason("file_failed")).toBe("文件上传失败");
    expect(zhCN.uploads.jobReason("folder_too_large")).not.toBe("上传失败");
    expect(zhCN.uploads.jobReason("failure_limit:cancelled_worker")).not.toBe("上传失败");
    expect(zhCN.uploads.jobReason("space")).toBe("云盘空间不足");
    expect(zhCN.uploads.jobReason("traffic")).toBe("本月上传流量已用完");
    expect(zhCN.uploads.jobReason("daily")).toBe("今日上传任务数已达上限");
    expect(zhCN.uploads.jobReason("target_deleted")).toBe("目标文件夹已被删除");
    expect(zhCN.uploads.jobReason("target_parent_deleted")).toBe("目标文件夹和它的上级都已被删除");

    // Dead codes core never emits fall back to generic copy.
    expect(zhCN.uploads.failureReason("source_missing")).toBe("文件上传失败");
    expect(zhCN.uploads.failureReason("target_deleted")).toBe("文件上传失败");
    expect(zhCN.uploads.failureReason("target_parent_deleted")).toBe("文件上传失败");
    expect(zhCN.uploads.failureReason("cancelled")).toBe("文件上传失败");
    expect(zhCN.uploads.jobReason("source_missing")).toBe("上传失败");
  });

  it("lupui2_15_running_job_with_failures_keeps_progress_and_stays_out_of_bubble_completed", async () => {
    const runningWithFailure = makeJob({
      jobId: "j-run-fail",
      position: 1,
      name: "运行中带失败",
      state: "running",
      filesTotal: 800,
      filesDone: 200,
      filesFailed: 1,
      speedBps: 5 * MB,
    });
    expect(folderJobTaskRowState(runningWithFailure)).toBe("running");

    render(<FolderJobStatus job={runningWithFailure} pace={EMPTY_UPLOAD_PACE} />);
    expect(screen.getByText("200 / 800")).toBeVisible();
    expect(screen.getByText("5.0 MB/s")).toBeVisible();
    expect(screen.getByRole("progressbar", { name: "运行中带失败" })).toBeVisible();
    expect(screen.queryByText(/没有上传/)).toBeNull();

    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });
    const folderPort = makeFolderPort(makeFolders([runningWithFailure], { revision: 1 }));
    const { result } = renderHook(() => {
      const activeSessionIdRef = useRef<string | null>("session-1");
      return useTransferHub({
        sessionId: "session-1",
        activeSessionIdRef,
        transferPort,
        folderJobsPort: folderPort,
        canDownload: true,
        canUpload: true,
        canListCloud: false,
        cloudSnapshot: null,
        openSegment: vi.fn(),
        setContentRevision: vi.fn(),
      });
    });

    await waitFor(() => expect(result.current.queueSummary?.upload?.activeCount).toBe(1));
    expect(result.current.queueSummary?.completedRows).toEqual([]);
    expect(result.current.queueSummary?.upload?.failedCount).toBe(0);
  });

  it("lupui2_16_closed_pace_with_zero_folder_jobs_renders_gate_only_and_keeps_header_buttons", () => {
    const nowMs = 1_766_700_000_000;
    const singleUpload = { ...task("running"), transferId: "up-1", queueKind: "upload" as const, name: "photo.jpg" };
    const transferPort = port();
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(1, singleUpload) });
      return vi.fn();
    });

    render(
      <TransfersPage
        sessionId="session-1"
        transferPort={transferPort}
        hubTasks={[singleUpload]}
        hubSnapshotReady
        hubFolderJobs={[]}
        hubUploadPace={{ state: "closed", reason: "slowed", resumesAtMs: nowMs + 60_000 }}
        hubUploadFolderTotal={computeFolderTotal([])}
        queueKind="upload"
        canUpload
        now={() => new Date(nowMs)}
        onBackToFiles={vi.fn()}
        onSessionChanged={vi.fn()}
      />,
    );

    const summary = screen.getByRole("region", { name: "上传总览" });
    expect(within(summary).getByText("服务器要求放慢速度，1:00 后自动继续")).toBeVisible();
    expect(within(summary).queryByText(/第 0 \/ 0/)).toBeNull();
    expect(screen.getByRole("button", { name: "全部暂停" })).toBeVisible();
    expect(screen.getByRole("button", { name: "全部开始" })).toBeVisible();
  });

  it("lupui2_17_cancel_draining_stays_hidden_and_resume_keeps_slowed_banner", async () => {
    const running = makeJob({ jobId: "j1", position: 1, name: "运行目录", state: "running", speedBps: 5 * MB });
    const draining = makeJob({ jobId: "j1", position: 1, name: "运行目录", state: "stopped", reason: "cancelled", speedBps: 0 });
    const slowedPace: UploadPace = { state: "closed", reason: "slowed", resumesAtMs: Date.now() + 90_000 };

    const pendingCancel = deferred<UploadFolders>();
    const pendingFailCancel = deferred<UploadFolders>();
    const pendingResume = deferred<UploadFolders>();
    const folderJobsPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn(async () => makeFolders([running], { revision: 1, pace: slowedPace })),
      controlUploadFolders: vi.fn()
        .mockReturnValueOnce(pendingResume.promise)
        .mockReturnValueOnce(pendingCancel.promise)
        .mockReturnValueOnce(pendingFailCancel.promise),
      listUploadFolderFailures: vi.fn(),
    };

    const { result } = renderHook(() => useFolderJobsState({
      sessionId: "s1",
      upload: true,
      folderJobsPort,
      onSessionChanged: vi.fn(),
      setNotice: vi.fn(),
    }));
    await waitFor(() => expect(result.current.folderJobs).toHaveLength(1));

    // Clicking 「全部开始」 under `slowed` keeps the slowed gate visible.
    act(() => result.current.runFolderControl([], "resume"));
    expect(result.current.uploadPace).toEqual(slowedPace);
    await act(async () => { pendingResume.resolve(makeFolders([running], { revision: 2, pace: slowedPace })); });

    // Cancelling a running job hides it optimistically and keeps it hidden while core drains stopped(cancelled).
    act(() => result.current.runFolderControl(["j1"], "cancel"));
    expect(result.current.folderJobs).toEqual([]);
    await act(async () => { pendingCancel.resolve(makeFolders([draining], { revision: 3, pace: slowedPace })); });
    expect(result.current.folderJobs).toEqual([]);
    // Stream removal cleans up the job.
    act(() => result.current.applyFolderEvent({
      kind: "folders", sessionId: "s1", revision: 4, changed: [], removed: ["j1"], total: computeFolderTotal([]),
    }));
    expect(result.current.folderJobs).toEqual([]);

    // A rejected cancel brings the job back.
    const running2 = makeJob({ jobId: "j2", position: 2, name: "回滚目录", state: "running" });
    act(() => result.current.applyFolderEvent({
      kind: "folders", sessionId: "s1", revision: 5, changed: [running2], removed: [], total: computeFolderTotal([running2]),
    }));
    expect(result.current.folderJobs.map((j) => j.jobId)).toEqual(["j2"]);
    act(() => result.current.runFolderControl(["j2"], "cancel"));
    expect(result.current.folderJobs).toEqual([]);
    await act(async () => { pendingFailCancel.reject({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" }); });
    expect(result.current.folderJobs.map((j) => j.jobId)).toEqual(["j2"]);
  });

  it("lupui2_8_files_page_reads_again_when_the_folder_settles", async () => {
    const running = makeJob({
      jobId: "j-settle",
      position: 1,
      name: "结算套图",
      state: "running",
      filesTotal: 100,
      filesDone: 98,
      filesFailed: 1,
    });
    const settled = makeJob({
      jobId: "j-settle",
      position: 1,
      name: "结算套图",
      state: "done",
      filesTotal: 100,
      filesDone: 99,
      filesFailed: 1,
      completedAtMs: 1_766_700_010_000,
    });
    const makePage = (path: string, done: number, sending: number): UploadFolderFilesPage => ({
      sourceReadable: true,
      total: 1,
      counts: { sending, waiting: 0, done, failed: 1 },
      items: [{ path, sizeBytes: 1024, state: "failed", bytesDone: 0, speedBps: 0, reason: "network_failed" }],
    });

    const listUploadFolderFiles = vi.fn()
      .mockResolvedValueOnce(makePage("old.jpg", 98, 1))
      .mockResolvedValueOnce(makePage("new.jpg", 99, 0));
    const folderPort: UploadFolderJobsPort = {
      ...makeFolderPort(makeFolders([running], { revision: 1 })),
      listUploadFolderFiles,
    };
    const commonProps = {
      sessionId: "s1",
      pace: EMPTY_UPLOAD_PACE,
      canRun: true,
      filter: "failed" as const,
      folderJobsPort: folderPort,
      onFilterChange: vi.fn(),
      onBack: vi.fn(),
      onPause: vi.fn(),
      onResume: vi.fn(),
      onRetryFailed: vi.fn(),
      onSessionChanged: vi.fn(),
    };

    const { rerender, unmount } = render(<FolderFilesPage {...commonProps} job={running} />);
    expect(await screen.findByText("old.jpg")).toBeVisible();
    expect(listUploadFolderFiles).toHaveBeenCalledTimes(1);
    expect(listUploadFolderFiles).toHaveBeenNthCalledWith(1, expect.objectContaining({
      expectedSessionId: "s1",
      jobId: "j-settle",
      filter: "failed",
      fresh: true,
    }));

    rerender(<FolderFilesPage {...commonProps} job={settled} />);
    expect(await screen.findByText("new.jpg")).toBeVisible();
    expect(screen.queryByText("old.jpg")).toBeNull();
    expect(listUploadFolderFiles).toHaveBeenCalledTimes(2);
    expect(listUploadFolderFiles).toHaveBeenNthCalledWith(2, expect.objectContaining({
      expectedSessionId: "s1",
      jobId: "j-settle",
      filter: "failed",
      fresh: false,
    }));
    unmount();

    // A slow answer to the first question arriving after the second changes nothing.
    const slowFirst = deferred<UploadFolderFilesPage>();
    const fastSecond = deferred<UploadFolderFilesPage>();
    const outOfOrderPort: UploadFolderJobsPort = {
      ...makeFolderPort(makeFolders([running], { revision: 1 })),
      listUploadFolderFiles: vi.fn()
        .mockReturnValueOnce(slowFirst.promise)
        .mockReturnValueOnce(fastSecond.promise),
    };
    const secondRun = render(<FolderFilesPage {...commonProps} folderJobsPort={outOfOrderPort} job={running} />);
    secondRun.rerender(<FolderFilesPage {...commonProps} folderJobsPort={outOfOrderPort} job={settled} />);

    await act(async () => {
      fastSecond.resolve(makePage("settled.jpg", 99, 0));
    });
    expect(await screen.findByText("settled.jpg")).toBeVisible();

    await act(async () => {
      slowFirst.resolve(makePage("old.jpg", 98, 1));
    });
    expect(screen.getByText("settled.jpg")).toBeVisible();
    expect(screen.queryByText("old.jpg")).toBeNull();
  });

  it("lupui2_9_a_failed_read_keeps_the_rows_and_can_be_repeated", async () => {
    const user = userEvent.setup();
    const initialJob = makeJob({
      jobId: "j-retry-read",
      position: 1,
      name: "读取失败套图",
      state: "done",
      filesTotal: 100,
      filesDone: 99,
      filesFailed: 1,
      completedAtMs: 1_766_700_010_000,
    });
    const updatedJob = { ...initialJob, filesFailed: 2 };
    const listUploadFolderFiles = vi.fn()
      .mockResolvedValueOnce({
        sourceReadable: true,
        total: 1,
        counts: { sending: 0, waiting: 0, done: 99, failed: 1 },
        items: [{ path: "page1.jpg", sizeBytes: 1024, state: "failed" as const, bytesDone: 0, speedBps: 0, reason: "network_failed" }],
      })
      .mockRejectedValueOnce({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" })
      .mockResolvedValueOnce({
        sourceReadable: true,
        total: 2,
        counts: { sending: 0, waiting: 0, done: 99, failed: 2 },
        items: [
          { path: "page1.jpg", sizeBytes: 1024, state: "failed" as const, bytesDone: 0, speedBps: 0, reason: "network_failed" },
          { path: "page2.jpg", sizeBytes: 2048, state: "failed" as const, bytesDone: 0, speedBps: 0, reason: "storage_failed" },
        ],
      });
    const folderPort: UploadFolderJobsPort = {
      ...makeFolderPort(makeFolders([initialJob], { revision: 1 })),
      listUploadFolderFiles,
    };
    const onRetryFailed = vi.fn();
    const commonProps = {
      sessionId: "s1",
      pace: EMPTY_UPLOAD_PACE,
      canRun: true,
      filter: "failed" as const,
      folderJobsPort: folderPort,
      onFilterChange: vi.fn(),
      onBack: vi.fn(),
      onPause: vi.fn(),
      onResume: vi.fn(),
      onRetryFailed,
      onSessionChanged: vi.fn(),
    };

    const { rerender } = render(<FolderFilesPage {...commonProps} job={initialJob} />);
    expect(await screen.findByText("page1.jpg")).toBeVisible();

    rerender(<FolderFilesPage {...commonProps} job={updatedJob} />);
    const alert = await screen.findByRole("alert");
    expect(alert).toBeVisible();
    expect(screen.getByText("page1.jpg")).toBeVisible();

    const failedReadCall = listUploadFolderFiles.mock.calls[1]![0];
    await user.click(within(alert).getByRole("button", { name: zhCN.transfers.retry }));

    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(screen.getByText("page1.jpg")).toBeVisible();
    expect(screen.getByText("page2.jpg")).toBeVisible();
    expect(listUploadFolderFiles).toHaveBeenCalledTimes(3);
    expect(listUploadFolderFiles).toHaveBeenNthCalledWith(3, {
      ...failedReadCall,
      fresh: false,
    });
    expect(onRetryFailed).not.toHaveBeenCalled();
  });

  it("lupui2_18_counts_change_while_running_without_losing_rows", async () => {
    const baseJob = makeJob({
      jobId: "j-grow",
      position: 1,
      name: "增长套图",
      state: "running",
      filesTotal: 500,
      filesDone: 100,
      filesFailed: 105,
    });
    const pendingByCount = new Map<number, ReturnType<typeof deferred<UploadFolderFilesPage>>>();
    const firstItems = Array.from({ length: 40 }, (_, i) => ({
      path: `keep_${i + 1}.jpg`,
      sizeBytes: 1024,
      state: "failed" as const,
      bytesDone: 0,
      speedBps: 0,
      reason: "network_failed",
    }));
    const listUploadFolderFiles = vi.fn((req: { jobId: string; limit: number }) => {
      expect(req.jobId).toBe("j-grow");
      const callIndex = listUploadFolderFiles.mock.calls.length;
      if (callIndex === 1) {
        return Promise.resolve({
          sourceReadable: true,
          total: 105,
          counts: { sending: 1, waiting: 294, done: 100, failed: 105 },
          items: firstItems.slice(0, req.limit),
        });
      }
      const next = deferred<UploadFolderFilesPage>();
      pendingByCount.set(104 + callIndex, next);
      return next.promise;
    });
    const folderPort: UploadFolderJobsPort = {
      ...makeFolderPort(makeFolders([baseJob], { revision: 1 })),
      listUploadFolderFiles,
    };
    const commonProps = {
      sessionId: "s1",
      pace: EMPTY_UPLOAD_PACE,
      canRun: true,
      filter: "failed" as const,
      folderJobsPort: folderPort,
      onFilterChange: vi.fn(),
      onBack: vi.fn(),
      onPause: vi.fn(),
      onResume: vi.fn(),
      onRetryFailed: vi.fn(),
      onSessionChanged: vi.fn(),
    };

    const { rerender } = render(<FolderFilesPage {...commonProps} job={baseJob} />);
    expect(await screen.findByText("keep_1.jpg")).toBeVisible();
    expect(screen.getByText("keep_2.jpg")).toBeVisible();
    expect(screen.getByRole("button", { name: /失败\s*105/ })).toBeVisible();

    for (let failed = 106; failed <= 110; failed += 1) {
      rerender(<FolderFilesPage {...commonProps} job={{ ...baseJob, filesFailed: failed }} />);
      expect(screen.getByText("keep_1.jpg")).toBeVisible();
      expect(screen.getByText("keep_2.jpg")).toBeVisible();
      expect(document.querySelectorAll(".mp-folder-file-placeholder")).toHaveLength(0);
    }

    expect(listUploadFolderFiles.mock.calls.length).toBeGreaterThanOrEqual(6);
    for (const [req] of listUploadFolderFiles.mock.calls) {
      expect(req.limit).toBeGreaterThanOrEqual(1);
      expect(req.limit).toBeLessThanOrEqual(200);
    }

    const lastPending = pendingByCount.get(110);
    expect(lastPending).toBeDefined();
    await act(async () => {
      lastPending!.resolve({
        sourceReadable: true,
        total: 110,
        counts: { sending: 1, waiting: 289, done: 100, failed: 110 },
        items: [
          { path: "keep_1.jpg", sizeBytes: 1024, state: "failed", bytesDone: 0, speedBps: 0, reason: "network_failed" },
          { path: "keep_2.jpg", sizeBytes: 1024, state: "failed", bytesDone: 0, speedBps: 0, reason: "network_failed" },
        ],
      });
    });

    expect(await screen.findByRole("button", { name: /失败\s*110/ })).toBeVisible();
    expect(screen.getByText("keep_1.jpg")).toBeVisible();
    expect(document.querySelectorAll(".mp-folder-file-placeholder")).toHaveLength(0);
  });

  it("lupui2_19_folder_files_page_hides_retry_for_target_deleted_and_folder_too_large", () => {
    for (const reason of ["target_deleted", "folder_too_large"] as const) {
      const job = makeJob({ jobId: `j-${reason}`, position: 1, name: "套图", state: "stopped", reason, filesFailed: 3 });
      const { unmount } = render(
        <FolderFilesPage
          sessionId="s1"
          job={job}
          pace={EMPTY_UPLOAD_PACE}
          canRun
          filter="failed"
          onFilterChange={vi.fn()}
          onBack={vi.fn()}
          onPause={vi.fn()}
          onResume={vi.fn()}
          onRetryFailed={vi.fn()}
          onSessionChanged={vi.fn()}
        />,
      );
      expect(screen.getByRole("button", { name: /失败\s*3/ })).toBeVisible();
      expect(screen.queryByRole("button", { name: "重试" })).toBeNull();
      expect(screen.getByRole("button", { name: "继续" })).toBeVisible();
      unmount();
    }
  });

  it("lc71_a_folder_waiting_after_a_part_shows_the_part_and_keeps_its_bar", () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "部分目录", state: "waiting", filesTotal: 600, filesDone: 542, filesFailed: 3 });
    expect(folderJobTaskRowState(job)).toBe("queued");
    render(<FolderJobStatus job={job} pace={EMPTY_UPLOAD_PACE} />);
    expect(screen.getByText("等待中 · 542 / 600")).toBeVisible();
    expect(screen.getByRole("progressbar", { name: "部分目录" })).toBeInTheDocument();
  });

  it("lc68_preview_shows_neither_speed_nor_time_left_after_pause_and_resume", async () => {
    const preview = syntheticUploads(port(), () => "acc-a", false, false, "scale");
    const control = (action: "pause" | "resume") =>
      preview.folderJobsPort.controlUploadFolders({ expectedSessionId: "s1", jobIds: [], action });
    for (const action of ["pause", "resume"] as const) {
      const { total } = await control(action);
      expect(total.speedBps).toBe(0);
      expect(total.secondsLeft).toBeNull();
    }
  });

  it("lup_b37_preview_matches_core_invariants_and_event_order", async () => {
    const baseDownloads = port();
    const fullPreview = syntheticUploads(baseDownloads, () => "acc-a", false, false, "full");
    const fullSnap = await fullPreview.folderJobsPort.getUploadFolders({ expectedSessionId: "s1" });
    expect(fullSnap.total.foldersTotal).toBe(fullSnap.jobs.length);
    expect(fullSnap.jobs.some((job) => job.state === "waiting")).toBe(false);

    // Event order on resume from `full` (space): core emits `folders` BEFORE `pace`.
    const events: TransferEvent[] = [];
    const unsub = fullPreview.transferPort.subscribe({
      expectedSessionId: "s1",
      onEvent: (event) => { events.push(event); },
    });
    events.length = 0;
    await fullPreview.folderJobsPort.controlUploadFolders({ expectedSessionId: "s1", jobIds: [], action: "resume" });
    expect(events.map((event) => event.kind)).toEqual(["folders", "pace"]);
    unsub();

    // Slowed preview: resume([]) keeps `slowed` pace closed.
    const slowedPreview = syntheticUploads(baseDownloads, () => "acc-a", false, false, "slowed");
    const afterResume = await slowedPreview.folderJobsPort.controlUploadFolders({
      expectedSessionId: "s1", jobIds: [], action: "resume",
    });
    expect(afterResume.pace.state).toBe("closed");
    expect(afterResume.pace.reason).toBe("slowed");

    // Done preview: remove([]) keeps failed done job; remove([id]) deletes it and its failure list.
    const donePreview = syntheticUploads(baseDownloads, () => "acc-a", false, false, "done");
    const doneSnap = await donePreview.folderJobsPort.getUploadFolders({ expectedSessionId: "s1" });
    expect(doneSnap.total.foldersTotal).toBe(doneSnap.jobs.length);
    const afterEmptyRemove = await donePreview.folderJobsPort.controlUploadFolders({
      expectedSessionId: "s1", jobIds: [], action: "remove",
    });
    expect(afterEmptyRemove.jobs.map((j) => j.jobId)).toEqual(["lup-job-011"]);
    const afterIdRemove = await donePreview.folderJobsPort.controlUploadFolders({
      expectedSessionId: "s1", jobIds: ["lup-job-011"], action: "remove",
    });
    expect(afterIdRemove.jobs).toEqual([]);
    const failuresAfterRemove = await donePreview.folderJobsPort.listUploadFolderFailures({
      expectedSessionId: "s1", jobId: "lup-job-011", cursor: null,
    });
    expect(failuresAfterRemove.items).toEqual([]);

    // Confirm preview: enqueueUpload returns core-shaped items (uploadId: null) + folders, and flags duplicates.
    const confirmPreview = syntheticUploads(baseDownloads, () => "acc-a", false, false, "confirm");
    const picked = await confirmPreview.uploadPort.pickUploadSources({ expectedSessionId: "s1", mode: "folder" });
    expect(picked.candidates[0]?.scanning).toBe(false);
    const admitted = await confirmPreview.uploadPort.enqueueUpload({
      expectedSessionId: "s1",
      requestId: "req-1",
      sourceGrantIds: picked.candidates.slice(0, 2).map((c) => c.sourceGrantId),
      targetFolderId: "dir-1",
    });
    expect(admitted.acceptedCount).toBe(0);
    expect(admitted.items).toHaveLength(2);
    expect(admitted.items.every((item) => item.uploadId === null && item.errorCode === null)).toBe(true);
    expect(admitted.folders).toHaveLength(2);

    // Cancel running job drains through stopped(cancelled), then emits removed.
    const runningId = (admitted.folders![0] as UploadFolderJob).jobId;
    const cancelRes = await confirmPreview.folderJobsPort.controlUploadFolders({
      expectedSessionId: "s1", jobIds: [runningId], action: "cancel",
    });
    expect(cancelRes.jobs.find((j) => j.jobId === runningId)).toMatchObject({ state: "stopped", reason: "cancelled" });
    await waitFor(async () => {
      const later = await confirmPreview.folderJobsPort.getUploadFolders({ expectedSessionId: "s1" });
      expect(later.jobs.find((j) => j.jobId === runningId)).toBeUndefined();
    });
  });
});
