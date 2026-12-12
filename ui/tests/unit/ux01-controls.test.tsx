import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import { TransfersPage } from "../../src/features/transfers/TransfersPage";
import type { ControlSettlement } from "../../src/features/transfers/hooks/useTransferControls";
import type { TransferPort, TransferStateName, TransferTask } from "../../src/features/transfers";
import { deferred, port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

// AUD-R04: the hub-side contract under coordination with the app lane —
// setHubOptimistic takes the exact batch map and hands back the settlement.
type SetHubOptimistic = (changes: ReadonlyMap<string, TransferStateName>) => ControlSettlement | void;

function createHub(transferPort: TransferPort) {
  const activeSessionIdRef = { current: "session-1" };
  const hook = renderHook(() => useTransferHub({
    sessionId: "session-1", activeSessionIdRef, transferPort,
    canDownload: true, canUpload: true, canListCloud: false, cloudSnapshot: null,
    askBeforeDownload: true, setActivePage: vi.fn(), setContentRevision: vi.fn(),
    onEnqueuedNotice: vi.fn(), onSessionChanged: vi.fn(),
  }));
  return { ...hook, activeSessionIdRef };
}

function mixedTasks(): TransferTask[] {
  const list: TransferTask[] = [];
  for (let i = 0; i < 1200; i += 1) list.push({ ...task("running"), transferId: `r-${i}`, sourceEntryId: `e-r-${i}`, name: `r-${i}.bin` });
  for (let i = 0; i < 100; i += 1) list.push({ ...task("running"), transferId: `u-${i}`, sourceEntryId: `e-u-${i}`, name: `u-${i}.bin`, queueKind: "upload" as const });
  list.push({ ...task("pausing"), transferId: "p-1", sourceEntryId: "e-p-1", name: "p-1.bin" });
  list.push({ ...task("completed"), transferId: "c-1", sourceEntryId: "e-c-1", name: "c-1.bin" });
  list.push({ ...task("failed"), transferId: "f-1", sourceEntryId: "e-f-1", name: "f-1.bin" });
  // TRF-UI-04: newest first, so the queued rows (created last) are the windowed top rows.
  for (let i = 0; i < 1200; i += 1) list.push({ ...task("queued"), transferId: `q-${i}`, sourceEntryId: `e-q-${i}`, name: `q-${i}.bin` });
  return list;
}

describe("UX-01 transfer controls (AUD-R04 / AUD-R07)", () => {
  it("ux01_pause_all_updates_queue_once_before_reply", async () => {
    const transferPort = port();
    const tasks = mixedTasks();
    const control = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    vi.mocked(transferPort.controlTask).mockReturnValue(control.promise);
    const settle = vi.fn();
    const onHubReconcile = vi.fn();
    const onOptimisticControl = vi.fn(() => settle);
    render(<TransfersPage sessionId="session-1" transferPort={transferPort} hubTasks={tasks} hubSnapshotReady
      hubOptimistic={new Map()} onOptimisticControl={onOptimisticControl} onHubReconcile={onHubReconcile}
      onRetryPending={vi.fn()} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);

    fireEvent.click(screen.getByRole("button", { name: "全部暂停" }));

    // AUD-R07: one exact batch before the reply — queued→paused, running→pausing,
    // uploads and uncontrollable entries untouched; the port keeps one batch.
    expect(onOptimisticControl).toHaveBeenCalledOnce();
    const changes = (onOptimisticControl.mock.calls[0] as unknown[])[0] as ReadonlyMap<string, TransferStateName>;
    expect(changes.size).toBe(2400);
    expect(changes.get("q-0")).toBe("paused");
    expect(changes.get("r-0")).toBe("pausing");
    expect(changes.has("u-0")).toBe(false);
    expect(changes.has("p-1")).toBe(false);
    expect(changes.has("c-1")).toBe(false);
    expect(changes.has("f-1")).toBe(false);
    expect(transferPort.controlTask).toHaveBeenCalledOnce();
    expect(vi.mocked(transferPort.controlTask).mock.calls[0]![0].transferIds).toHaveLength(2400);
    // Same-frame projection: the rows are updated before the backend replies.
    expect(document.querySelector('[data-task-id="q-1199"]')).toHaveAttribute("data-state", "paused");
    expect(document.querySelector('[data-task-id="q-1198"]')).toHaveAttribute("data-state", "paused");

    // Delayed reply with partial skips: exactly one authoritative read-back,
    // settled through the settlement callback (not the legacy reconcile).
    const authoritative = tasks.map((item) => item.state === "running" && item.queueKind !== "upload"
      ? { ...item, state: "pausing" as const } : item);
    vi.mocked(transferPort.getSnapshot).mockResolvedValueOnce(snapshot(3, ...authoritative));
    await act(async () => control.resolve({ snapshot: snapshot(2, ...authoritative), skippedCount: 2 }));
    expect(transferPort.getSnapshot).toHaveBeenCalledTimes(1);
    expect(screen.getByText(/已跳过 2 项/)).toBeVisible();
    expect(settle).toHaveBeenCalledTimes(1);
    expect(settle).toHaveBeenCalledWith(expect.objectContaining({ revision: 3 }));
    expect(onHubReconcile).not.toHaveBeenCalled();
    // Skipped queued items fall back to the authoritative state, no stranded override.
    expect(document.querySelector('[data-task-id="q-1199"]')).toHaveAttribute("data-state", "queued");
  });

  it("ux01_pause_all_uploads_are_never_optimistically_changed", async () => {
    const transferPort = port();
    const control = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    vi.mocked(transferPort.controlTask).mockReturnValue(control.promise);
    const up = { ...task("running"), transferId: "u-1", sourceEntryId: "e-u-1", name: "up.bin", queueKind: "upload" as const };
    const onOptimisticControl = vi.fn();
    render(<TransfersPage sessionId="session-1" transferPort={transferPort} queueKind="upload" canUpload
      hubTasks={[up]} hubSnapshotReady hubOptimistic={new Map()}
      onOptimisticControl={onOptimisticControl} onHubReconcile={vi.fn()}
      onRetryPending={vi.fn()} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "暂停 up.bin" }));
    expect(onOptimisticControl).not.toHaveBeenCalled();
    expect(document.querySelector('[data-task-id="u-1"]')).toHaveAttribute("data-state", "running");
    expect(transferPort.controlTask).toHaveBeenCalledWith({
      transferIds: ["u-1"], action: "pause", expectedSessionId: "session-1",
    });
    await act(async () => control.resolve({ snapshot: snapshot(1, up), skippedCount: 1 }));
  });

  it("ux01_control_settles_after_real_page_unmount", async () => {
    const transferPort = port();
    const hub = createHub(transferPort);
    const subscribe = vi.mocked(transferPort.subscribe).mock.calls[0]?.[0];
    const hubSet = hub.result.current.setHubOptimistic as unknown as SetHubOptimistic;
    const deliveries: unknown[][] = [];
    const onOptimisticControl = (changes: ReadonlyMap<string, TransferStateName>) => {
      const log: unknown[] = [];
      deliveries.push(log);
      const settle = hubSet(changes);
      return (result: Parameters<ControlSettlement>[0]) => { log.push(result); settle?.(result); };
    };
    const renderHubPage = () => render(<TransfersPage sessionId="session-1" transferPort={transferPort}
      hubTasks={hub.result.current.transferRows} hubSnapshotReady
      hubOptimistic={hub.result.current.optimisticOverrides}
      onOptimisticControl={onOptimisticControl}
      onHubReconcile={hub.result.current.reconcileHubSnapshot}
      onRetryPending={vi.fn()} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);
    const hubRow = (id: string) => hub.result.current.transferRows.find((row) => row.transferId === id);

    // --- success after a real page unmount: the hub still finishes the operation.
    const running1 = { ...task("running"), transferId: "task-1", name: "one.bin" };
    act(() => subscribe?.onEvent({ kind: "snapshot", ...snapshot(1, running1) }));
    const control1 = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    vi.mocked(transferPort.controlTask).mockReturnValueOnce(control1.promise);
    let view = renderHubPage();
    fireEvent.click(screen.getByRole("button", { name: "暂停 one.bin" }));
    expect(hub.result.current.optimisticOverrides.get("task-1")?.state).toBe("pausing");
    view.unmount();
    const paused1 = { ...running1, state: "paused" as const };
    await act(async () => control1.resolve({ snapshot: snapshot(2, paused1), skippedCount: 0 }));
    expect(deliveries[0]).toHaveLength(1); // settlement ran despite the unmount
    await waitFor(() => expect(hub.result.current.optimisticOverrides.has("task-1")).toBe(false));
    expect(hubRow("task-1")?.state).toBe("paused");

    // --- an authoritative event that arrives before the reply must not strand
    // or wipe the pending override; the settlement then finalizes it.
    const running2 = { ...task("running"), transferId: "task-2", name: "two.bin" };
    act(() => subscribe?.onEvent({ kind: "snapshot", ...snapshot(3, paused1, running2) }));
    const control2 = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    vi.mocked(transferPort.controlTask).mockReturnValueOnce(control2.promise);
    view = renderHubPage();
    fireEvent.click(screen.getByRole("button", { name: "暂停 two.bin" }));
    act(() => subscribe?.onEvent({ kind: "delta", sessionId: "session-1", revision: 4,
      update: { type: "task", task: { ...running2, transferredBytes: 80 } } }));
    expect(hubRow("task-2")?.state).toBe("pausing");
    view.unmount();
    const paused2 = { ...running2, state: "paused" as const };
    await act(async () => control2.resolve({ snapshot: snapshot(5, paused1, paused2), skippedCount: 0 }));
    expect(hub.result.current.optimisticOverrides.has("task-2")).toBe(false);
    expect(hubRow("task-2")?.state).toBe("paused");

    // --- failure after unmount: exactly one read-back settles the hub back.
    const running3 = { ...task("running"), transferId: "task-3", name: "three.bin" };
    act(() => subscribe?.onEvent({ kind: "snapshot", ...snapshot(6, paused1, paused2, running3) }));
    const control3 = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    vi.mocked(transferPort.controlTask).mockReturnValueOnce(control3.promise);
    view = renderHubPage();
    fireEvent.click(screen.getByRole("button", { name: "暂停 three.bin" }));
    view.unmount();
    const readback = snapshot(7, paused1, paused2, running3);
    vi.mocked(transferPort.getSnapshot).mockResolvedValueOnce(readback);
    await act(async () => control3.reject({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" }));
    expect(deliveries[2]).toHaveLength(1);
    await waitFor(() => expect(hub.result.current.optimisticOverrides.has("task-3")).toBe(false));
    expect(hubRow("task-3")?.state).toBe("running");

    // --- account switch: the command settles with null on every completion path.
    const running4 = { ...task("running"), transferId: "task-4", name: "four.bin" };
    act(() => subscribe?.onEvent({ kind: "snapshot", ...snapshot(8, paused1, paused2, running3, running4) }));
    const control4 = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    vi.mocked(transferPort.controlTask).mockReturnValueOnce(control4.promise);
    view = renderHubPage();
    fireEvent.click(screen.getByRole("button", { name: "暂停 four.bin" }));
    view.unmount();
    hub.activeSessionIdRef.current = "session-2";
    await act(async () => control4.reject({ code: "session_changed", messageKey: "session.changed", retry: "none" }));
    expect(deliveries[3]).toEqual([null]);

    // --- a stale settlement must not clear a newer override on the same task.
    hub.activeSessionIdRef.current = "session-1";
    let settleA: ReturnType<SetHubOptimistic> | undefined;
    let settleB: ReturnType<SetHubOptimistic> | undefined;
    act(() => { settleA = hubSet(new Map([["task-1", "pausing"] as const])); });
    act(() => { settleB = hubSet(new Map([["task-1", "queued"] as const])); });
    act(() => settleA?.(snapshot(9, running1)));
    expect(hub.result.current.optimisticOverrides.get("task-1")?.state).toBe("queued");
    expect(hubRow("task-1")?.state).toBe("queued");
    act(() => settleB?.(snapshot(10, { ...running1, state: "queued" as const }, paused2, running3, running4)));
    expect(hub.result.current.optimisticOverrides.has("task-1")).toBe(false);
    expect(hubRow("task-1")?.state).toBe("queued");
  });

  it("ux01_control_snapshot_reply_keeps_newer_override_on_other_task", async () => {
    const transferPort = port();
    const first = { ...task("queued"), transferId: "task-a", name: "a.bin" };
    const second = { ...task("queued"), transferId: "task-b", name: "b.bin" };
    const onOptimisticControl = vi.fn();
    render(<TransfersPage sessionId="session-1" transferPort={transferPort} hubTasks={[first, second]}
      hubSnapshotReady hubOptimistic={new Map()} onOptimisticControl={onOptimisticControl}
      onHubReconcile={vi.fn()} onRetryPending={vi.fn()} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);

    const controlA = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    const controlB = deferred<Awaited<ReturnType<TransferPort["controlTask"]>>>();
    vi.mocked(transferPort.controlTask)
      .mockReturnValueOnce(controlA.promise)
      .mockReturnValueOnce(controlB.promise);
    fireEvent.click(screen.getByRole("button", { name: "暂停 a.bin" }));
    fireEvent.click(screen.getByRole("button", { name: "暂停 b.bin" }));

    // A settles with a stale view where B is still queued; B's newer override wins.
    await act(async () => controlA.resolve({ snapshot: snapshot(2, { ...first, state: "paused" as const }, second), skippedCount: 0 }));
    expect(document.querySelector('[data-task-id="task-a"]')).toHaveAttribute("data-state", "paused");
    expect(document.querySelector('[data-task-id="task-b"]')).toHaveAttribute("data-state", "paused");
    await act(async () => controlB.resolve({ snapshot: snapshot(3, { ...first, state: "paused" as const }, { ...second, state: "paused" as const }), skippedCount: 0 }));
    expect(document.querySelector('[data-task-id="task-b"]')).toHaveAttribute("data-state", "paused");
  });
});
