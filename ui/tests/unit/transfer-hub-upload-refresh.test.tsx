import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import type { TransferEvent, TransferTask } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(() => { cleanup(); vi.useRealTimers(); });

function uploadTask(state: string, transferId: string): TransferTask {
  return {
    ...task("running"),
    transferId,
    queueKind: "upload",
    state: state as TransferTask["state"],
    transferredBytes: state === "completed" ? task("completed").transferredBytes : 25,
  };
}

function hub(onUploadCompleted = vi.fn()) {
  const source = port();
  let receive!: (event: TransferEvent) => void;
  vi.mocked(source.subscribe).mockImplementation(({ onEvent }) => {
    receive = onEvent;
    onEvent({ kind: "snapshot", ...snapshot(0, uploadTask("running", "up-1")) });
    return vi.fn();
  });
  const setContentRevision = vi.fn();
  // Stable object identity: a fresh literal per render would re-arm the
  // subscription effect forever (existing hub tests hoist it for the same reason).
  const options = {
    sessionId: "session-1", activeSessionIdRef: { current: "session-1" }, transferPort: source,
    canDownload: false, canUpload: true, canListCloud: false, cloudSnapshot: null,
    setActivePage: vi.fn(), setContentRevision, onUploadCompleted,
  };
  const { result, unmount } = renderHook(() => useTransferHub(options));
  return { result, unmount, receive, setContentRevision, onUploadCompleted };
}

const delta = (revision: number, t: TransferTask): TransferEvent =>
  ({ kind: "delta", sessionId: "session-1", revision, update: { type: "task", task: t } });

it("upload completion does not bump contentRevision", () => {
  vi.useFakeTimers();
  const { unmount, receive, setContentRevision } = hub();
  act(() => { receive(delta(1, uploadTask("completed", "up-1"))); });
  act(() => { vi.advanceTimersByTime(5000); });
  expect(setContentRevision).not.toHaveBeenCalled();
  unmount();
});

it("onUploadCompleted is debounced to one call per second", () => {
  vi.useFakeTimers();
  const { unmount, receive, onUploadCompleted } = hub();
  act(() => {
    receive(delta(1, uploadTask("completed", "up-1")));
    receive(delta(2, uploadTask("completed", "up-2")));
    receive(delta(3, uploadTask("completed", "up-3")));
  });
  act(() => { vi.advanceTimersByTime(999); });
  expect(onUploadCompleted).not.toHaveBeenCalled();
  act(() => { vi.advanceTimersByTime(1); });
  expect(onUploadCompleted).toHaveBeenCalledTimes(1);
  act(() => { vi.advanceTimersByTime(3000); });
  expect(onUploadCompleted).toHaveBeenCalledTimes(1);
  // A completion after the quiet window starts a new coalescing period.
  act(() => { receive(delta(4, uploadTask("completed", "up-4"))); });
  act(() => { vi.advanceTimersByTime(1000); });
  expect(onUploadCompleted).toHaveBeenCalledTimes(2);
  unmount();
});
