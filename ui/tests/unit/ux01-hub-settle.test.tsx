import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { DriveEntry } from "../../src/domain/drive";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import type { TransferEvent, TransferPort, TransferTask } from "../../src/features/transfers";
import { deferred, port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

const entry: DriveEntry = { id: "e-1", name: "one.bin", kind: "file", category: "other", sizeBytes: 10, modifiedAt: null, starred: false };
const destination = { destinationGrant: "grant-1", destinationLabel: "下载" };
type Settle = (s: { tasks: TransferTask[]; revision?: number } | null) => void;

function createHub(transferPort: TransferPort, activeSessionIdRef: { current: string | null } = { current: "session-1" }) {
  return renderHook(
    ({ sessionId }: { sessionId: string }) => useTransferHub({
      sessionId, activeSessionIdRef, transferPort,
      canDownload: true, canUpload: true, canListCloud: false, cloudSnapshot: null,
      askBeforeDownload: true, setActivePage: vi.fn(), setContentRevision: vi.fn(),
      onEnqueuedNotice: vi.fn(), onSessionChanged: vi.fn(),
    }),
    { initialProps: { sessionId: "session-1" } },
  );
}

// Seeds the hub with authoritative rows via the queue subscription. Revisions must be
// consecutive so createQueueHub does not treat a delta as out-of-order and resync.
function seedPort(...tasks: TransferTask[]): { transferPort: TransferPort; publish: (event: TransferEvent) => void } {
  const transferPort = port();
  let publish!: (event: TransferEvent) => void;
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    publish = onEvent;
    onEvent({ kind: "snapshot", sessionId: "session-1", revision: 0, tasks });
    return vi.fn();
  });
  return { transferPort, publish: (event) => publish(event) };
}

const rowState = (rows: TransferTask[], id: string) => rows.find((row) => row.transferId === id)?.state;

describe("UX-01 hub settlement (AUD-R01 / R04 / R07)", () => {
  it("ux01_delete_not_added_never_enqueues", async () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockRejectedValueOnce({
      code: "outcome_unknown", messageKey: "transfer.outcome_unknown", retry: "reconcile",
    });
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    await waitFor(() => expect(result.current.pendingDownloads[0]?.status).toBe("notAdded"), { timeout: 1_000 });
    const requestId = result.current.pendingDownloads[0]!.requestId;

    // Deleting an un-added / lost-response row must not probe with enqueue/prepare; only a
    // read-only getSnapshot may reconcile, and the row keeps an indeterminate notice.
    act(() => result.current.revokePendingDownload([requestId]));
    expect(result.current.pendingDownloads).toHaveLength(0);
    expect(transferPort.enqueueDownload).toHaveBeenCalledOnce();
    expect(transferPort.removeRecords).not.toHaveBeenCalled();
    expect(result.current.transferNotice).toContain("未知");
    await waitFor(() => expect(transferPort.getSnapshot).toHaveBeenCalledTimes(1), { timeout: 1_000 });

    // Repeated delete is a no-op now that the row is gone: no extra enqueue, no extra read.
    act(() => result.current.revokePendingDownload([requestId]));
    expect(transferPort.enqueueDownload).toHaveBeenCalledOnce();
    await Promise.resolve();
    expect(transferPort.getSnapshot).toHaveBeenCalledTimes(1);
  });

  it("ux01_delete_definite_failure_only_clears_local", async () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockRejectedValueOnce({
      code: "drive_not_found", messageKey: "transfer.drive_not_found", retry: "none",
    });
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    await waitFor(() => expect(result.current.pendingDownloads[0]?.status).toBe("notAdded"), { timeout: 1_000 });
    const requestId = result.current.pendingDownloads[0]!.requestId;

    act(() => result.current.revokePendingDownload([requestId]));
    expect(result.current.pendingDownloads).toHaveLength(0);
    expect(transferPort.enqueueDownload).toHaveBeenCalledOnce();
    expect(transferPort.getSnapshot).not.toHaveBeenCalled();
    expect(result.current.transferNotice).toBeNull();
  });

  it("ux01_delete_one_request_keeps_sibling_request", async () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockRejectedValueOnce({
      code: "outcome_unknown", messageKey: "transfer.outcome_unknown", retry: "reconcile",
    });
    const secondEnqueue = deferred<Awaited<ReturnType<typeof transferPort.enqueueDownload>>>();
    vi.mocked(transferPort.enqueueDownload).mockReturnValueOnce(secondEnqueue.promise);
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    await waitFor(() => expect(result.current.pendingDownloads[0]?.status).toBe("notAdded"), { timeout: 1_000 });
    const failedRequestId = result.current.pendingDownloads[0]!.requestId;
    // A new request for the same source stays in flight; deleting the failed one must not touch it.
    act(() => result.current.startDownload([entry], destination));
    const inflightRequestId = result.current.pendingDownloads.find((item) => item.status === "preparing")!.requestId;
    expect(inflightRequestId).not.toBe(failedRequestId);

    act(() => result.current.revokePendingDownload([failedRequestId]));
    expect(result.current.pendingDownloads.map((item) => item.requestId)).toEqual([inflightRequestId]);
    expect(transferPort.enqueueDownload).toHaveBeenCalledTimes(2);
    await act(async () => secondEnqueue.resolve({ acceptedTransferIds: [], partialFailures: [], snapshot: snapshot(1) }));
  });

  it("ux01_in_flight_delete_cancels_late_accept_once_without_re_enqueue", async () => {
    const transferPort = port();
    const enqueue = deferred<Awaited<ReturnType<typeof transferPort.enqueueDownload>>>();
    vi.mocked(transferPort.enqueueDownload).mockReturnValue(enqueue.promise);
    const { result } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    const requestId = result.current.pendingDownloads[0]!.requestId;
    act(() => result.current.revokePendingDownload([requestId]));
    expect(result.current.transferRows.some((row) => row.pendingRequestId === requestId)).toBe(false);
    expect(transferPort.enqueueDownload).toHaveBeenCalledOnce();

    await act(async () => enqueue.resolve({ acceptedTransferIds: ["task-1"], partialFailures: [], snapshot: snapshot(1, task("queued")) }));
    await waitFor(() => expect(transferPort.controlTask).toHaveBeenCalledTimes(1), { timeout: 1_000 });
    expect(transferPort.controlTask).toHaveBeenCalledWith({ transferIds: ["task-1"], action: "cancel", expectedSessionId: "session-1" });
    expect(transferPort.enqueueDownload).toHaveBeenCalledOnce();
    expect(transferPort.removeRecords).not.toHaveBeenCalled();
  });

  it("ux01_hub_settle_clears_override_on_success", () => {
    const { transferPort } = seedPort(task("running"));
    const { result } = createHub(transferPort);
    expect(rowState(result.current.transferRows, "task-1")).toBe("running");
    let settle!: Settle;
    act(() => { settle = result.current.setHubOptimistic(new Map([["task-1", "pausing" as const]])); });
    expect(rowState(result.current.transferRows, "task-1")).toBe("pausing");

    act(() => settle(snapshot(1, task("running"))));
    expect(rowState(result.current.transferRows, "task-1")).toBe("running");
  });

  it("ux01_hub_settle_with_null_withdraws_override_and_keeps_last_authoritative", () => {
    const { transferPort } = seedPort(task("running"));
    const { result } = createHub(transferPort);
    let settle!: Settle;
    act(() => { settle = result.current.setHubOptimistic(new Map([["task-1", "pausing" as const]])); });
    expect(rowState(result.current.transferRows, "task-1")).toBe("pausing");

    // The read-only snapshot also failed: withdraw the override, fall back to the last authoritative row.
    act(() => settle(null));
    expect(rowState(result.current.transferRows, "task-1")).toBe("running");
  });

  it("ux01_hub_stale_settle_cannot_clear_a_newer_override", () => {
    const { transferPort } = seedPort(task("running"));
    const { result } = createHub(transferPort);
    let settleA!: Settle;
    let settleB!: Settle;
    act(() => { settleA = result.current.setHubOptimistic(new Map([["task-1", "pausing" as const]])); });
    act(() => { settleB = result.current.setHubOptimistic(new Map([["task-1", "queued" as const]])); });
    expect(rowState(result.current.transferRows, "task-1")).toBe("queued");

    // An older operation settling must not wipe the newer override ("旧操作不得清后发覆盖").
    act(() => settleA(snapshot(1, task("running"))));
    expect(rowState(result.current.transferRows, "task-1")).toBe("queued");
    act(() => settleB(snapshot(2, task("running"))));
    expect(rowState(result.current.transferRows, "task-1")).toBe("running");
  });

  it("ux01_hub_ignores_stale_snapshot_revision_on_settle", () => {
    const { transferPort } = seedPort(task("running"));
    const { result } = createHub(transferPort);
    // A newer authoritative snapshot (rev 5, completed) lands first.
    act(() => result.current.reconcileHubSnapshot(snapshot(5, task("completed"))));
    let settle!: Settle;
    act(() => { settle = result.current.setHubOptimistic(new Map([["task-1", "pausing" as const]])); });
    expect(rowState(result.current.transferRows, "task-1")).toBe("pausing");

    // A late settle carrying an older revision withdraws the override but must not overwrite
    // the fresher completed row.
    act(() => settle(snapshot(3, task("running"))));
    expect(rowState(result.current.transferRows, "task-1")).toBe("completed");
  });

  it("ux01_hub_settle_after_session_switch_is_ignored", async () => {
    const activeSessionIdRef = { current: "session-1" };
    const { transferPort } = seedPort(task("running"));
    const { result, rerender } = createHub(transferPort, activeSessionIdRef);
    let settle!: Settle;
    act(() => { settle = result.current.setHubOptimistic(new Map([["task-1", "pausing" as const]])); });
    expect(rowState(result.current.transferRows, "task-1")).toBe("pausing");

    // Switch account/session: the hub resets its overrides, and a settle for the old session is dropped.
    activeSessionIdRef.current = "session-2";
    rerender({ sessionId: "session-2" });
    expect(result.current.transferRows).toHaveLength(0);
    expect(() => act(() => settle(snapshot(1, task("running"))))).not.toThrow();
    expect(result.current.transferRows).toHaveLength(0);
  });

  it("ux01_hub_control_batch_applies_once_and_leaves_uploads_untouched", () => {
    const up: TransferTask = { ...task("running"), transferId: "up-1", queueKind: "upload" };
    const { transferPort } = seedPort(task("running"), { ...task("queued"), transferId: "d-2" }, up);
    const { result } = createHub(transferPort);
    let settle!: Settle;
    act(() => {
      settle = result.current.setHubOptimistic(new Map([
        ["task-1", "pausing" as const], ["d-2", "paused" as const], ["up-1", "paused" as const],
      ]));
    });
    expect(rowState(result.current.transferRows, "task-1")).toBe("pausing");
    expect(rowState(result.current.transferRows, "d-2")).toBe("paused");
    expect(rowState(result.current.transferRows, "up-1")).toBe("running");
    expect(typeof settle).toBe("function");

    act(() => settle(snapshot(1, task("running"), { ...task("queued"), transferId: "d-2" }, up)));
    expect(rowState(result.current.transferRows, "task-1")).toBe("running");
    expect(rowState(result.current.transferRows, "d-2")).toBe("queued");
  });
});
