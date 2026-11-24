import { expect, it } from "vitest";
import { applyTransferEvent, createInitialTransfersState } from "../../src/features/transfers/state/reducer";
import type { TransferEvent } from "../../src/features/transfers";
import { snapshot, task } from "./transfer-fixture";

it("applies only consecutive same-session deltas and never rolls back a snapshot", () => {
  const initial = createInitialTransfersState("session-1");
  const delta = (revision: number, sessionId = "session-1"): TransferEvent => ({
    kind: "delta", sessionId, revision, update: { type: "task", task: task("paused") },
  });
  expect(applyTransferEvent(initial, delta(1)).state).toBe(initial);
  const loaded = applyTransferEvent(initial, { kind: "snapshot", ...snapshot(1, task()) }).state;
  for (const event of [delta(4), delta(1), delta(2, "old"), { kind: "snapshot", ...snapshot(0) } as const]) {
    expect(applyTransferEvent(loaded, event).state).toBe(loaded);
  }
  const updated = applyTransferEvent(loaded, delta(2)).state;
  expect(updated.revision).toBe(2);
  expect(updated.tasks[0]?.state).toBe("paused");
  expect(applyTransferEvent(updated, {
    kind: "delta", sessionId: "session-1", revision: 3, update: { type: "removed", transferId: "task-1" },
  }).state.tasks).toEqual([]);
});
