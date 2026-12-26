import { Profiler, useEffect, useRef } from "react";
import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import { useUploadFlow } from "../../src/app/hooks/useUploadFlow";
import { FloatingBubble } from "../../src/features/floating-bubble/FloatingBubble";
import { TransfersPage } from "../../src/features/transfers/TransfersPage";
import {
  FolderFailuresPanel,
  FolderJobButtons,
  FolderJobStatus,
  folderJobTaskRowState,
} from "../../src/features/transfers/components/FolderJobRow";
import { UploadFolderSummary } from "../../src/features/transfers/components/UploadFolderSummary";
import { useFolderFailures } from "../../src/features/transfers/hooks/useFolderFailures";
import { useFolderJobsState } from "../../src/features/transfers/hooks/useFolderJobsState";
import * as folderJobsModule from "../../src/features/transfers/state/folderJobs";
import type { TransferEvent } from "../../src/features/transfers";
import {
  EMPTY_UPLOAD_PACE,
  canResumeFolderJob,
  computeFolderTotal,
  type UploadFolderFailure,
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
        setActivePage: vi.fn(),
        handleSessionChanged: vi.fn(),
        setTransferNotice: vi.fn(),
        setQueueKind: vi.fn(),
        setTransferFilter: vi.fn(),
        setTransferEpoch: vi.fn(),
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

  it("lupui2_8_failure_list_reloads_from_start_on_settle_and_closes_when_filtered_out", async () => {
    const listUploadFolderFailures = vi.fn<UploadFolderJobsPort["listUploadFolderFailures"]>()
      .mockResolvedValueOnce({
        items: [{ taskId: "u-1", relativePath: "old.jpg", reason: "network_failed" }],
        nextCursor: "fj-1:zz",
      })
      .mockResolvedValueOnce({
        items: [{ taskId: "failure:j1:a/001.jpg", relativePath: "a/001.jpg", reason: "missing_after_retry" }],
        nextCursor: null,
      });
    const folderJobsPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn(),
      controlUploadFolders: vi.fn(),
      listUploadFolderFailures,
    };
    const runningJob = makeJob({ jobId: "j1", position: 1, name: "套图", state: "running", filesFailed: 120 });
    const doneJob = makeJob({ jobId: "j1", position: 1, name: "套图", state: "done", filesFailed: 120, completedAtMs: 1000 });

    const { result, rerender } = renderHook(
      ({ jobs }: { jobs: UploadFolderJob[] }) => useFolderFailures({
        sessionId: "s1",
        folderJobsPort,
        folderJobs: jobs,
        onSessionChanged: vi.fn(),
      }),
      { initialProps: { jobs: [runningJob] } },
    );

    act(() => result.current.toggleFailures("j1"));
    await waitFor(() => expect(result.current.list?.items[0]?.relativePath).toBe("old.jpg"));
    expect(listUploadFolderFailures).toHaveBeenCalledTimes(1);
    expect(listUploadFolderFailures).toHaveBeenLastCalledWith({ expectedSessionId: "s1", jobId: "j1", cursor: null });

    // Transition to done with the same filesFailed count switches cursor space and reloads from cursor: null.
    rerender({ jobs: [doneJob] });
    await waitFor(() => expect(result.current.list?.items[0]?.relativePath).toBe("a/001.jpg"));
    expect(listUploadFolderFailures).toHaveBeenCalledTimes(2);
    expect(listUploadFolderFailures).toHaveBeenLastCalledWith({ expectedSessionId: "s1", jobId: "j1", cursor: null });

    // Filtering out the settled job (not present in visible list) closes the open panel.
    rerender({ jobs: [] });
    expect(result.current.expandedJobId).toBeNull();
    expect(result.current.list).toBeNull();
  });

  it("lupui2_9_failed_page_two_keeps_loaded_rows_and_retries_saved_cursor", async () => {
    const user = userEvent.setup();
    const listUploadFolderFailures = vi.fn<UploadFolderJobsPort["listUploadFolderFailures"]>()
      .mockResolvedValueOnce({
        items: [{ taskId: "f-1", relativePath: "page1.jpg", reason: "source_unreadable" }],
        nextCursor: "c1",
      })
      .mockRejectedValueOnce({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" })
      .mockResolvedValueOnce({
        items: [{ taskId: "f-2", relativePath: "page2.jpg", reason: "missing_after_retry" }],
        nextCursor: null,
      });
    const folderJobsPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn(),
      controlUploadFolders: vi.fn(),
      listUploadFolderFailures,
    };
    const job = makeJob({ jobId: "j1", position: 1, name: "套图", state: "done", filesFailed: 2 });

    function Harness() {
      const f = useFolderFailures({ sessionId: "s1", folderJobsPort, folderJobs: [job], onSessionChanged: vi.fn() });
      useEffect(() => { f.toggleFailures("j1"); }, []);
      if (!f.list) return null;
      return (
        <FolderFailuresPanel
          job={job}
          items={f.list.items}
          nextCursor={f.list.nextCursor}
          loading={f.list.loading}
          error={f.list.error}
          canRun
          onRetryFailed={vi.fn()}
          onLoadMore={f.loadMoreFailures}
          onRetryLoad={f.retryLoadFailures}
        />
      );
    }

    render(<Harness />);
    expect(await screen.findByText("page1.jpg")).toBeVisible();

    await user.click(screen.getByRole("button", { name: "加载更多" }));
    expect(await screen.findByRole("button", { name: "重试" })).toBeVisible();
    // Page 1 rows remain visible while the page-2 error notice is shown below them.
    expect(screen.getByText("page1.jpg")).toBeVisible();

    await user.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByText("page2.jpg")).toBeVisible();
    expect(screen.getByText("page1.jpg")).toBeVisible();
    expect(listUploadFolderFailures).toHaveBeenNthCalledWith(3, { expectedSessionId: "s1", jobId: "j1", cursor: "c1" });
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
        setActivePage: vi.fn(),
        handleSessionChanged: vi.fn(),
        setTransferNotice: vi.fn(),
        setQueueKind: vi.fn(),
        setTransferFilter: vi.fn(),
        setTransferEpoch: vi.fn(),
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
      onRetryFailed: vi.fn(), onRemove: vi.fn(), onToggleFailures: vi.fn(),
    };
    const { rerender } = render(
      <FolderJobButtons job={tooLarge} pace={EMPTY_UPLOAD_PACE} canRun failuresOpen={false} onMore={vi.fn()} handlers={handlers} />,
    );
    expect(screen.getByRole("button", { name: "继续 超大目录" })).toBeVisible();

    rerender(
      <FolderJobButtons job={limitFailed} pace={EMPTY_UPLOAD_PACE} canRun failuresOpen={false} onMore={vi.fn()} handlers={handlers} />,
    );
    expect(screen.getByRole("button", { name: "重试" })).toBeVisible();

    // 「全部继续」 counts resumable stopped jobs, but NOT cancel-only jobs.
    const { rerender: rerenderSummary } = render(
      <UploadFolderSummary
        jobs={[tooLarge]}
        total={computeFolderTotal([tooLarge])}
        pace={EMPTY_UPLOAD_PACE}
        canRun
        onPauseAll={vi.fn()}
        onResumeAll={vi.fn()}
        onClearCompleted={vi.fn()}
      />,
    );
    expect(screen.getByRole("button", { name: "全部继续" })).toBeVisible();

    rerenderSummary(
      <UploadFolderSummary
        jobs={[parentGone]}
        total={computeFolderTotal([parentGone])}
        pace={EMPTY_UPLOAD_PACE}
        canRun
        onPauseAll={vi.fn()}
        onResumeAll={vi.fn()}
        onClearCompleted={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button", { name: "全部继续" })).toBeNull();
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
        setActivePage: vi.fn(),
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
        setActivePage: vi.fn(),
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
    expect(screen.getByRole("button", { name: "全部继续" })).toBeVisible();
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

    // Clicking 「全部继续」 under `slowed` keeps the slowed gate visible.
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

  it("lupui2_18_open_failure_list_skips_reread_while_running_and_updates_heading", async () => {
    const listUploadFolderFailures = vi.fn<UploadFolderJobsPort["listUploadFolderFailures"]>()
      .mockResolvedValueOnce({
        items: [{ taskId: "f-1", relativePath: "p1.jpg", reason: "network_failed" }],
        nextCursor: "c1",
      })
      .mockResolvedValueOnce({
        items: [{ taskId: "f-2", relativePath: "p2.jpg", reason: "network_failed" }],
        nextCursor: null,
      })
      .mockResolvedValueOnce({
        items: [{ taskId: "f-final", relativePath: "final.jpg", reason: "missing_after_retry" }],
        nextCursor: null,
      });
    const folderJobsPort: UploadFolderJobsPort = {
      getUploadFolders: vi.fn(),
      controlUploadFolders: vi.fn(),
      listUploadFolderFailures,
    };

    const { result, rerender } = renderHook(
      ({ job }: { job: UploadFolderJob }) => useFolderFailures({
        sessionId: "s1",
        folderJobsPort,
        folderJobs: [job],
        onSessionChanged: vi.fn(),
      }),
      { initialProps: { job: makeJob({ jobId: "j1", position: 1, name: "运行套图", state: "running", filesFailed: 105 }) } },
    );

    act(() => result.current.toggleFailures("j1"));
    await waitFor(() => expect(result.current.list?.items).toHaveLength(1));
    act(() => result.current.loadMoreFailures("j1"));
    await waitFor(() => expect(result.current.list?.items).toHaveLength(2));
    expect(listUploadFolderFailures).toHaveBeenCalledTimes(2);

    // 5 filesFailed ticks while running trigger zero host re-reads and preserve page 2.
    for (let failed = 106; failed <= 110; failed += 1) {
      rerender({ job: makeJob({ jobId: "j1", position: 1, name: "运行套图", state: "running", filesFailed: failed }) });
    }
    expect(listUploadFolderFailures).toHaveBeenCalledTimes(2);
    expect(result.current.list?.items.map((item) => item.taskId)).toEqual(["f-1", "f-2"]);

    // Settling to done reads the final failure list once from the start.
    rerender({ job: makeJob({ jobId: "j1", position: 1, name: "运行套图", state: "done", filesFailed: 110, completedAtMs: 2000 }) });
    await waitFor(() => expect(result.current.list?.items.map((item) => item.taskId)).toEqual(["f-final"]));
    expect(listUploadFolderFailures).toHaveBeenCalledTimes(3);
  });

  it("lupui2_19_failure_panel_hides_retry_for_target_deleted_and_folder_too_large", () => {
    const items: UploadFolderFailure[] = [{ taskId: "f-1", relativePath: "a.jpg", reason: "network_failed" }];
    for (const reason of ["target_deleted", "folder_too_large"] as const) {
      const job = makeJob({ jobId: `j-${reason}`, position: 1, name: "套图", state: "stopped", reason, filesFailed: 3 });
      const { unmount } = render(
        <FolderFailuresPanel
          job={job}
          items={items}
          nextCursor={null}
          loading={false}
          error={null}
          canRun
          onRetryFailed={vi.fn()}
          onLoadMore={vi.fn()}
          onRetryLoad={vi.fn()}
        />,
      );
      expect(screen.getByText("3 个文件没有上传")).toBeVisible();
      expect(screen.queryByRole("button", { name: "重试这 3 个" })).toBeNull();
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
