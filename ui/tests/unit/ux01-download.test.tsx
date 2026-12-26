import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion } from "../../src/components";
import type { DriveEntry } from "../../src/domain/drive";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import { TransfersPage } from "../../src/features/transfers/TransfersPage";
import type { TransferEvent, TransferPort, TransferTask } from "../../src/features/transfers";
import { deferred, port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

const entry: DriveEntry = { id: "e-1", name: "one.bin", kind: "file", category: "other", sizeBytes: 10, modifiedAt: null, starred: false };
const entry2: DriveEntry = { ...entry, id: "e-2", name: "two.bin" };
const destination = { destinationGrant: "grant-1", destinationLabel: "下载" };

function createHub(transferPort: TransferPort, askBeforeDownload = true) {
  const activeSessionIdRef = { current: "session-1" };
  const openSegment = vi.fn();
  const onEnqueuedNotice = vi.fn();
  const onSessionChanged = vi.fn();
  const wrapper = ({ children }: { children: ReactNode }) => (
    <FeedbackProvider dismissLabel="关闭">
      {children}
      <FeedbackRegion id="app" />
    </FeedbackProvider>
  );
  const hook = renderHook(() => useTransferHub({
    sessionId: "session-1", activeSessionIdRef, transferPort,
    canDownload: true, canUpload: true, canListCloud: false, cloudSnapshot: null,
    askBeforeDownload, openSegment, setContentRevision: vi.fn(), onEnqueuedNotice, onSessionChanged,
  }), { wrapper });
  return { ...hook, openSegment, onEnqueuedNotice, onSessionChanged };
}

function renderTransfers({ transferPort, tasks, initialFilter, onRemovePendingRows = vi.fn(), onOptimisticControl = vi.fn() }: {
  transferPort: TransferPort;
  tasks: TransferTask[];
  initialFilter?: "active" | "completed" | "failed";
  onRemovePendingRows?: (tasks: TransferTask[]) => void;
  onOptimisticControl?: (changes: ReadonlyMap<string, TransferTask["state"]>) => void;
}) {
  return {
    onRemovePendingRows,
    onOptimisticControl,
    ...render(<TransfersPage sessionId="session-1" transferPort={transferPort} hubTasks={tasks} hubSnapshotReady initialFilter={initialFilter}
      hubOptimistic={new Map()} onRemovePendingRows={onRemovePendingRows} onOptimisticControl={onOptimisticControl}
      onHubReconcile={vi.fn()} onRetryPending={vi.fn()} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />),
  };
}

describe("UX-01 download and transfer hub", () => {
  it("ux01_download_closes_and_shows_pending_before_backend", () => {
    const transferPort = port();
    const pendingEnqueue = deferred<Awaited<ReturnType<typeof transferPort.enqueueDownload>>>();
    vi.mocked(transferPort.enqueueDownload).mockReturnValue(pendingEnqueue.promise);
    const { result, onEnqueuedNotice } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    expect(result.current.transferRows.some((row) => row.pendingKind === "preparing" && row.name === entry.name)).toBe(true);
    expect(transferPort.enqueueDownload).toHaveBeenCalledOnce();
    expect(onEnqueuedNotice).toHaveBeenCalledOnce();
  });

  it("ux01_duplicate_download_while_pending_is_merged", () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockReturnValue(new Promise(() => undefined));
    const { result, onEnqueuedNotice } = createHub(transferPort);
    act(() => result.current.startDownload([entry, entry2], destination));
    act(() => result.current.startDownload([entry2, entry], destination));
    expect(transferPort.enqueueDownload).toHaveBeenCalledOnce();
    expect(result.current.transferRows.filter((row) => row.pendingKind === "preparing")).toHaveLength(2);
    expect(onEnqueuedNotice).toHaveBeenLastCalledWith("正在加入下载队列", "check", expect.any(Object));
  });

  it("ux01_partial_failure_row_and_toast_no_banner", async () => {
    const transferPort = port();
    const enqueue = deferred<Awaited<ReturnType<TransferPort["enqueueDownload"]>>>();
    vi.mocked(transferPort.enqueueDownload).mockReturnValueOnce(enqueue.promise);
    const { result, onEnqueuedNotice } = createHub(transferPort);
    act(() => result.current.startDownload([entry, entry2], destination));
    act(() => result.current.setTransferNotice("文件夹为空，没有可下载的文件。"));
    const accepted = { ...task("queued"), sourceEntryId: entry.id, name: entry.name };
    await act(async () => enqueue.resolve({
      acceptedTransferIds: [accepted.transferId],
      partialFailures: [{ entryId: entry2.id, name: entry2.name, code: "drive_not_found" }],
      snapshot: snapshot(1, accepted),
    }));

    expect(result.current.transferRows).toEqual([
      accepted,
      expect.objectContaining({
        sourceEntryId: entry2.id,
        pendingKind: "rejected",
        state: "failed",
        error: expect.objectContaining({ code: "drive_not_found" }),
      }),
    ]);
    const notice = screen.getByRole("alert");
    expect(notice).toHaveTextContent(entry2.name);
    expect(notice).toHaveClass("mp-inline-notice", "mp-inline-notice--error");
    expect(onEnqueuedNotice.mock.calls.filter(([, icon]) => icon === "alert")).toEqual([]);
    expect(result.current.transferNotice).toBeNull();
  });

  it("ux01_download_partial_failure_retries_only_rejected_with_new_request", async () => {
    const transferPort = port();
    const rejected = { entryId: entry2.id, name: entry2.name, code: "drive_not_found" };
    vi.mocked(transferPort.enqueueDownload).mockResolvedValueOnce({
      acceptedTransferIds: ["task-accepted"], partialFailures: [rejected], snapshot: snapshot(1, { ...task("queued"), transferId: "task-accepted" }),
    });
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry, entry2], destination));
    await waitFor(() => expect(result.current.transferRows.some((row) => row.pendingKind === "rejected")).toBe(true), { timeout: 1_000 });
    const firstRequestId = vi.mocked(transferPort.enqueueDownload).mock.calls[0]![0].requestId;
    act(() => result.current.retryPendingDownload(firstRequestId));
    expect(transferPort.enqueueDownload).toHaveBeenCalledTimes(2);
    expect(vi.mocked(transferPort.enqueueDownload).mock.calls[1]![0].entryIds).toEqual([entry2.id]);
    expect(vi.mocked(transferPort.enqueueDownload).mock.calls[1]![0].requestId).not.toBe(firstRequestId);
    expect(result.current.transferNotice).toBeNull();
  });

  it("ux01_enqueue_lost_response_retry_does_not_duplicate", async () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockRejectedValueOnce({ code: "outcome_unknown", messageKey: "transfer.outcome_unknown", retry: "reconcile" });
    const replay = deferred<Awaited<ReturnType<typeof transferPort.enqueueDownload>>>();
    vi.mocked(transferPort.enqueueDownload).mockReturnValueOnce(replay.promise);
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    await waitFor(() => expect(result.current.transferRows[0]?.pendingKind).toBe("notAdded"), { timeout: 1_000 });
    const requestId = vi.mocked(transferPort.enqueueDownload).mock.calls[0]![0].requestId;
    act(() => result.current.retryPendingDownload(requestId));
    expect(vi.mocked(transferPort.enqueueDownload).mock.calls[1]![0].requestId).toBe(requestId);
    expect(result.current.transferNotice).toBeNull();
    await act(async () => replay.resolve({ acceptedTransferIds: ["task-1"], partialFailures: [], snapshot: snapshot(2, task("queued")) }));
    await waitFor(() => expect(result.current.pendingDownloads).toHaveLength(0), { timeout: 1_000 });
    expect(result.current.transferNotice).toBeNull();
  });

  it("ux01_empty_folder_clears_pending_with_notice", async () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockResolvedValue({ acceptedTransferIds: [], partialFailures: [], snapshot: snapshot(1) });
    const { result, openSegment } = createHub(transferPort);
    act(() => result.current.startDownload([{ ...entry, kind: "folder", category: "folder" }], destination));
    await waitFor(() => expect(result.current.pendingDownloads).toHaveLength(0));
    expect(result.current.transferNotice).toContain("文件夹为空");
    expect(openSegment).toHaveBeenCalledExactlyOnceWith("download", "active");
  });

  it("ux01_pending_cancel_after_backend_accepts", async () => {
    const transferPort = port();
    const enqueue = deferred<Awaited<ReturnType<typeof transferPort.enqueueDownload>>>();
    vi.mocked(transferPort.enqueueDownload).mockReturnValue(enqueue.promise);
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    const requestId = result.current.pendingDownloads[0]!.requestId;
    act(() => result.current.revokePendingDownload([requestId]));
    expect(result.current.transferRows.some((row) => row.pendingRequestId === requestId)).toBe(false);
    await act(async () => enqueue.resolve({ acceptedTransferIds: ["task-1"], partialFailures: [], snapshot: snapshot(1, task("queued")) }));
    await waitFor(() => expect(transferPort.controlTask).toHaveBeenCalledWith({
      transferIds: ["task-1"], action: "cancel", expectedSessionId: "session-1",
    }));
    expect(transferPort.removeRecords).not.toHaveBeenCalled();
  });

  it("ux01_mixed_delete_routes_running_preparing_completed", async () => {
    const transferPort = port();
    const pending = { ...task("preparing"), transferId: "pending:req:e-1", pendingKind: "preparing" as const, pendingRequestId: "req" };
    const running = { ...task("running"), transferId: "running" };
    const removePending = vi.fn();
    renderTransfers({ transferPort, tasks: [running, pending], onRemovePendingRows: removePending });
    fireEvent.click(document.querySelector('[data-task-id="running"]')!);
    fireEvent.click(document.querySelector('[data-task-id="pending:req:e-1"]')!, { ctrlKey: true });
    fireEvent.click(document.querySelector(".mp-content-title-row .mp-header-actions .mp-btn--danger-tone")!);
    expect(removePending).toHaveBeenCalledWith([expect.objectContaining({ pendingRequestId: "req" })]);
    fireEvent.click(screen.getByRole("button", { name: "取消这项下载" }));
    await waitFor(() => expect(transferPort.controlTask).toHaveBeenCalledWith({ transferIds: ["running"], action: "cancel", expectedSessionId: "session-1" }));
    cleanup();
    const completedPort = port();
    const completed = { ...task("completed"), transferId: "completed" };
    renderTransfers({ transferPort: completedPort, tasks: [completed], initialFilter: "completed" });
    fireEvent.click(document.querySelector('[data-task-id="completed"]')!);
    fireEvent.click(document.querySelector(".mp-content-title-row .mp-header-actions .mp-btn--danger-tone")!);
    fireEvent.click(screen.getByRole("button", { name: "仅移除记录" }));
    await waitFor(() => expect(completedPort.removeRecords).toHaveBeenCalledWith({ transferIds: ["completed"], deleteLocalFiles: false, expectedSessionId: "session-1" }));
  });

  it("ux01_no_ask_download_fallback_removes_pending", async () => {
    const transferPort = port();
    vi.mocked(transferPort.prepareDestination).mockResolvedValue({ destinationGrant: "", destinationLabel: "", fellBack: true });
    const { result } = createHub(transferPort, false);
    act(() => result.current.handleDownload([entry]));
    await waitFor(() => expect(result.current.downloadRequest?.entries).toEqual([entry]));
    expect(result.current.pendingDownloads).toHaveLength(0);
    expect(transferPort.enqueueDownload).not.toHaveBeenCalled();
    cleanup();

    const directPort = port();
    const directEnqueue = deferred<Awaited<ReturnType<TransferPort["enqueueDownload"]>>>();
    vi.mocked(directPort.enqueueDownload).mockReturnValue(directEnqueue.promise);
    const direct = createHub(directPort, false);
    act(() => direct.result.current.handleDownload([entry]));
    await waitFor(() => expect(directPort.enqueueDownload).toHaveBeenCalled());
    expect(direct.result.current.pendingDownloads).toHaveLength(1);
    expect(directPort.enqueueDownload).toHaveBeenCalledWith({
      entryIds: [entry.id], destinationGrant: "grant", expectedSessionId: "session-1", requestId: expect.any(String),
    });
    await act(async () => directEnqueue.resolve({ acceptedTransferIds: [], snapshot: snapshot(1), partialFailures: [] }));
  });

  it("ux01_control_pause_is_optimistic_and_reconciles", async () => {
    const transferPort = port();
    const control = deferred<Awaited<ReturnType<typeof transferPort.controlTask>>>();
    vi.mocked(transferPort.controlTask).mockReturnValue(control.promise);
    const running = task("running");
    const onOptimisticControl = vi.fn();
    renderTransfers({ transferPort, tasks: [running], onOptimisticControl });
    fireEvent.click(screen.getByRole("button", { name: "暂停 fixture.bin" }));
    expect(document.querySelector('[data-task-id="task-1"]')).toHaveAttribute("data-state", "pausing");
    expect(onOptimisticControl).toHaveBeenCalledWith(new Map([["task-1", "pausing"]]));
    await act(async () => control.resolve({ snapshot: snapshot(1, { ...running, state: "pausing" }), skippedCount: 0 }));
    await waitFor(() => expect(document.querySelector('[data-task-id="task-1"]')).toHaveAttribute("data-state", "pausing"));
  });

  it("ux01_control_failure_reconciles_to_snapshot", async () => {
    const transferPort = port();
    const running = task("running");
    vi.mocked(transferPort.controlTask).mockRejectedValueOnce({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" });
    vi.mocked(transferPort.getSnapshot).mockResolvedValue(snapshot(2, { ...running, state: "running" }));
    renderTransfers({ transferPort, tasks: [running] });
    fireEvent.click(screen.getByRole("button", { name: "暂停 fixture.bin" }));
    await waitFor(() => expect(transferPort.getSnapshot).toHaveBeenCalled());
    await waitFor(() => expect(document.querySelector('[data-task-id="task-1"]')).toHaveAttribute("data-state", "running"));
  });

  it("ux01_progress_event_during_pending_control_keeps_optimistic_state", async () => {
    const transferPort = port();
    let publish: ((event: TransferEvent) => void) | undefined;
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      publish = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0, task("running")) });
      return vi.fn();
    });
    const control = deferred<Awaited<ReturnType<typeof transferPort.controlTask>>>();
    vi.mocked(transferPort.controlTask).mockReturnValue(control.promise);
    renderTransfers({ transferPort, tasks: [task("running")] });
    fireEvent.click(screen.getByRole("button", { name: "暂停 fixture.bin" }));
    act(() => publish?.({ kind: "delta", sessionId: "session-1", revision: 1, update: { type: "task", task: { ...task("running"), transferredBytes: 75 } } }));
    expect(document.querySelector('[data-task-id="task-1"]')).toHaveAttribute("data-state", "pausing");
    await act(async () => control.resolve({ snapshot: snapshot(1, { ...task("running"), state: "pausing" }), skippedCount: 0 }));
  });

  it("ux01_snapshot_during_pending_enqueue_keeps_placeholders", () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockReturnValue(new Promise(() => undefined));
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    const subscribe = vi.mocked(transferPort.subscribe).mock.calls[0]?.[0];
    act(() => subscribe?.onEvent({ kind: "snapshot", ...snapshot(3) }));
    expect(result.current.transferRows.some((row) => row.pendingKind === "preparing")).toBe(true);
  });

  it("ux01_transfers_remount_keeps_pending_and_optimistic", () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockReturnValue(new Promise(() => undefined));
    const { result, rerender } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    const requestId = result.current.pendingDownloads[0]!.requestId;
    const subscribe = vi.mocked(transferPort.subscribe).mock.calls[0]?.[0];
    act(() => subscribe?.onEvent({ kind: "snapshot", ...snapshot(1, { ...task("running"), transferId: "task-1" }) }));
    act(() => result.current.setHubOptimistic(new Map([["task-1", "pausing"]])));
    rerender();
    expect(result.current.transferRows.find((row) => row.pendingRequestId === requestId)?.pendingKind).toBe("preparing");
    expect(result.current.transferRows.find((row) => row.transferId === "task-1")?.state).toBe("pausing");
  });

  it("ux01_pause_all_resume_all_optimistic", () => {
    const transferPort = port();
    const queued = { ...task("queued"), transferId: "queued" };
    const running = { ...task("running"), transferId: "running" };
    const onOptimisticControl = vi.fn();
    renderTransfers({ transferPort, tasks: [queued, running], onOptimisticControl });
    fireEvent.click(screen.getByRole("button", { name: "全部暂停" }));
    // AUD-R07: one exact batch — queued pauses straight to paused, running to pausing.
    expect(onOptimisticControl).toHaveBeenCalledOnce();
    expect(onOptimisticControl).toHaveBeenCalledWith(new Map([["queued", "paused"], ["running", "pausing"]]));
    cleanup();
    const paused = { ...task("paused"), transferId: "paused" };
    const resumeHub = vi.fn();
    renderTransfers({ transferPort: port(), tasks: [paused], onOptimisticControl: resumeHub });
    fireEvent.click(screen.getByRole("button", { name: "全部继续" }));
    expect(resumeHub).toHaveBeenCalledWith(new Map([["paused", "queued"]]));
  });
});
