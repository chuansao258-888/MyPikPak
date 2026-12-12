import { expect, it } from "vitest";
import {
  applyTransferEvent,
  applyTransferSnapshot,
  createInitialTransfersState,
  setTransferFilter,
  visibleTransferTasks,
} from "../../src/features/transfers/state/reducer";
import type { TransferEvent, TransferTask, TransfersState } from "../../src/features/transfers";
import { snapshot, task } from "./transfer-fixture";

function created(id: string, overrides: Partial<TransferTask> = {}): TransferTask {
  return { ...task("queued"), transferId: id, name: `${id}.bin`, ...overrides };
}

function loaded(...tasks: TransferTask[]): TransfersState {
  return applyTransferSnapshot(createInitialTransfersState("session-1"), snapshot(0, ...tasks));
}

const visibleIds = (state: TransfersState) => visibleTransferTasks(state).map((t) => t.transferId);
const delta = (revision: number, t: TransferTask): TransferEvent =>
  ({ kind: "delta", sessionId: "session-1", revision, update: { type: "task", task: t } });

it("trf_ui_04_active_newest_first", () => {
  const download = loaded(
    created("a"),
    created("b", { state: "running" }),
    created("c", { state: "failed" }),
  );
  expect(download.tasks.map((t) => t.transferId)).toEqual(["a", "b", "c"]);
  expect(visibleIds(download)).toEqual(["c", "b", "a"]);
  const upload = loaded(
    created("d1", { queueKind: "download" }),
    created("u1", { queueKind: "upload" }),
    created("u2", { queueKind: "upload", state: "running" }),
  );
  expect(visibleIds({ ...upload, queueKind: "upload" })).toEqual(["u2", "u1"]);
});

it("trf_ui_04_new_delta_task_on_top", () => {
  const base = loaded(created("a", { state: "running" }));
  const { state } = applyTransferEvent(base, delta(1, created("b", { state: "running" })));
  expect(state.tasks.map((t) => t.transferId)).toEqual(["a", "b"]);
  expect(visibleIds(state)).toEqual(["b", "a"]);
  // The optimistic preparing shape used by the hub's pending rows.
  const { state: withPreparing } = applyTransferEvent(state, delta(2, created("p", {
    state: "preparing", pendingKind: "preparing", transferId: "pending:req-1:e1",
  })));
  expect(withPreparing.tasks.map((t) => t.transferId)).toEqual(["a", "b", "pending:req-1:e1"]);
  expect(visibleIds(withPreparing)).toEqual(["pending:req-1:e1", "b", "a"]);
});

it("trf_ui_04_progress_delta_keeps_position", () => {
  const base = loaded(
    created("a", { state: "running", transferredBytes: 20 }),
    created("b", { state: "running", transferredBytes: 40 }),
  );
  expect(visibleIds(base)).toEqual(["b", "a"]);
  const { state: progressed } = applyTransferEvent(base, delta(1,
    created("b", { state: "running", transferredBytes: 60 })));
  expect(visibleIds(progressed)).toEqual(["b", "a"]);
  const { state: settled } = applyTransferEvent(progressed, delta(2,
    created("a", { state: "paused", transferredBytes: 25 })));
  expect(visibleIds(settled)).toEqual(["b", "a"]);
});

it("trf_ui_04_completed_by_completed_at_desc", () => {
  const base = loaded(
    created("cn", { state: "completed", completedAt: null }),
    created("c1", { state: "completed", completedAt: "2026-11-22T10:00:00Z" }),
    created("c2", { state: "completed", completedAt: "2026-11-22T12:00:00Z" }),
    created("c2b", { state: "completed", completedAt: "2026-11-22T12:00:00Z" }),
  );
  const state = setTransferFilter(base, "completed");
  // Descending time first; the equal 12:00 pair falls back to reverse creation
  // order; the null row keeps its reverse-creation place.
  expect(visibleIds(state)).toEqual(["c2b", "c2", "c1", "cn"]);
});
