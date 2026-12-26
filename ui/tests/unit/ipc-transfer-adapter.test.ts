import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createQueueHub } from "../../src/ipc/queueHub";
import { createTransferAdapter } from "../../src/ipc/transferAdapter";
import type { TransferEvent } from "../../src/features/transfers";
import { deferred, snapshot, task } from "./transfer-fixture";

const commands = vi.hoisted(() => ({
  transferSubscribe: vi.fn(),
  transferGetSnapshot: vi.fn(),
  transferPickDirectory: vi.fn(),
  diagnosticsLogUi: vi.fn(async () => undefined),
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class<T> {
    constructor(public onmessage: (event: T) => void) {}
  },
}));

beforeEach(() => {
  commands.transferSubscribe.mockReset();
  commands.transferGetSnapshot.mockReset();
  commands.transferPickDirectory.mockReset();
  commands.diagnosticsLogUi.mockReset().mockResolvedValue(undefined);
});

afterEach(() => {
  vi.useRealTimers();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

it("buffers before the snapshot, deduplicates, and makes one read for an overlapping gap", async () => {
  const { transferPort, canDownload } = createTransferAdapter({ operations: [] });
  expect(canDownload).toBe(false);
  const initial = deferred<ReturnType<typeof snapshot>>();
  const recovered = deferred<ReturnType<typeof snapshot>>();
  commands.transferGetSnapshot.mockReturnValueOnce(initial.promise).mockReturnValueOnce(recovered.promise);
  commands.transferSubscribe.mockResolvedValue(undefined);
  const received = vi.fn();
  const unsubscribe = transferPort.subscribe({ expectedSessionId: "session-1", onEvent: received });
  const channel = commands.transferSubscribe.mock.calls[0]![1] as { onmessage: (event: TransferEvent) => void };
  const delta = (revision: number, sessionId = "session-1"): TransferEvent => ({
    kind: "delta", sessionId, revision, update: { type: "task", task: task() },
  });
  channel.onmessage(delta(2));
  channel.onmessage(delta(10, "old"));
  initial.resolve(snapshot(1));
  await vi.waitFor(() => expect(received.mock.calls.map(([event]) => event.revision)).toEqual([1, 2]));
  channel.onmessage(delta(2));
  channel.onmessage(delta(5));
  channel.onmessage({ kind: "resync_required", sessionId: "session-1", revision: 4 });
  channel.onmessage(delta(6));
  expect(commands.transferGetSnapshot).toHaveBeenCalledTimes(2);
  recovered.resolve(snapshot(4, task("paused")));
  // LUPUI2-3: resync_required is forwarded to listeners alongside the task snapshot recovery.
  await vi.waitFor(() => expect(received.mock.calls.map(([event]) => event.revision)).toEqual([1, 2, 4, 4, 5, 6]));
  expect(received.mock.calls[2]![0]).toEqual({ kind: "resync_required", sessionId: "session-1", revision: 4 });
  unsubscribe();
  channel.onmessage(delta(7));
  expect(received).toHaveBeenCalledTimes(6);
});

it("preserves upload queue metadata from the IPC DTO", async () => {
  const { transferPort } = createTransferAdapter({ operations: [] });
  commands.transferSubscribe.mockResolvedValue(undefined);
  commands.transferGetSnapshot.mockResolvedValueOnce({
    sessionId: "session-1",
    revision: 1,
    tasks: [{
      transferId: "upload-1", queueKind: "upload", hashing: true, targetFolderId: "folder-1",
      sourceReverifyRequired: true, sourceEntryId: "", name: "upload.bin", category: "other",
      transferredBytes: 1, totalBytes: 2, speedBytesPerSec: null, state: "paused",
      destinationLabel: "云盘", completedAt: null, canDeleteLocalFile: false,
      error: { code: "source_unreadable", messageKey: "upload.source_unreadable", retry: "reconcile" },
    }],
  });
  const received = vi.fn();
  const unsubscribe = transferPort.subscribe({ expectedSessionId: "session-1", onEvent: received });
  await vi.waitFor(() => expect(received).toHaveBeenCalled());
  expect(received.mock.calls[0]![0].tasks[0]).toMatchObject({
    queueKind: "upload", hashing: true, targetFolderId: "folder-1", sourceReverifyRequired: true,
  });
  unsubscribe();
});

it("maps the default and picker to the same IPC command with different pick flags", async () => {  const { transferPort } = createTransferAdapter({ operations: [] });
  commands.transferPickDirectory.mockResolvedValueOnce({
    cancelled: false, destination: { destinationGrant: "grant", destinationLabel: "下载" }, fellBack: false,
  }).mockResolvedValueOnce({ cancelled: true });
  const input = { expectedSessionId: "session-1" };
  await expect(transferPort.prepareDestination(input)).resolves.toEqual({
    destinationGrant: "grant", destinationLabel: "下载", fellBack: false,
  });
  await expect(transferPort.pickDestination(input)).resolves.toEqual({ cancelled: true });
  expect(commands.transferPickDirectory.mock.calls).toEqual([[{ ...input, pick: false }], [{ ...input, pick: true }]]);
});

it("lupui2_3_resync_required_reaches_folder_stream_regardless_of_task_revision", async () => {
  const { transferPort } = createTransferAdapter({ operations: [] });
  commands.transferSubscribe.mockResolvedValue(undefined);
  commands.transferGetSnapshot
    .mockResolvedValueOnce(snapshot(0))
    .mockResolvedValueOnce(snapshot(3, task("running")));
  const onResyncFolders = vi.fn();
  const hub = createQueueHub(transferPort, "session-1", onResyncFolders);
  const received = vi.fn();
  const unsubscribe = hub.subscribe({ expectedSessionId: "session-1", onEvent: received });
  const channel = commands.transferSubscribe.mock.calls[0]![1] as { onmessage: (event: unknown) => void };

  await vi.waitFor(() => expect(received).toHaveBeenCalledWith({ kind: "snapshot", ...snapshot(0) }));
  expect(commands.transferGetSnapshot).toHaveBeenCalledTimes(1);

  // Lag with task revision still at 0: folder stream resyncs without redundant task snapshot read.
  channel.onmessage({ kind: "resync_required", sessionId: "session-1", revision: 0 });
  expect(onResyncFolders).toHaveBeenCalledTimes(1);
  expect(commands.transferGetSnapshot).toHaveBeenCalledTimes(1);

  // Lag with higher task revision: both folder stream and task snapshot resync.
  channel.onmessage({ kind: "resync_required", sessionId: "session-1", revision: 3 });
  expect(onResyncFolders).toHaveBeenCalledTimes(2);
  await vi.waitFor(() => expect(received).toHaveBeenCalledWith({ kind: "snapshot", ...snapshot(3, task("running")) }));
  expect(commands.transferGetSnapshot.mock.calls.length).toBeGreaterThanOrEqual(2);
  unsubscribe();
});

it("lupui2_4_folder_scan_followed_by_next_task_delta_triggers_zero_snapshot_reads", async () => {
  const { transferPort } = createTransferAdapter({ operations: [] });
  commands.transferSubscribe.mockResolvedValue(undefined);
  commands.transferGetSnapshot.mockResolvedValueOnce(snapshot(5));
  const received = vi.fn();
  const unsubscribe = transferPort.subscribe({ expectedSessionId: "session-1", onEvent: received });
  const channel = commands.transferSubscribe.mock.calls[0]![1] as { onmessage: (event: unknown) => void };

  await vi.waitFor(() => expect(received).toHaveBeenCalledWith({ kind: "snapshot", ...snapshot(5) }));
  expect(commands.transferGetSnapshot).toHaveBeenCalledTimes(1);

  channel.onmessage({ kind: "folder_scan", sessionId: "session-1", revision: 5, grantId: "g1", files: 100, bytes: 1024, done: false });
  channel.onmessage({ kind: "folder_scan", sessionId: "session-1", revision: 5, grantId: "g1", files: 800, bytes: 8192, done: true });
  channel.onmessage({ kind: "delta", sessionId: "session-1", revision: 6, update: { type: "task", task: task("running") } });

  expect(commands.transferGetSnapshot).toHaveBeenCalledTimes(1);
  expect(received.mock.calls.map(([event]) => event.kind)).toEqual(["snapshot", "folder_scan", "folder_scan", "delta"]);
  expect(received.mock.calls[3]![0].revision).toBe(6);
  unsubscribe();
});

it("lupui2_13_malformed_folder_event_logs_and_throttles_resync_without_user_error", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-12-26T00:00:00Z"));
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  const { transferPort } = createTransferAdapter({ operations: [] });
  commands.transferSubscribe.mockResolvedValue(undefined);
  commands.transferGetSnapshot.mockResolvedValueOnce(snapshot(2));
  const onResyncFolders = vi.fn();
  const onError = vi.fn();
  const hub = createQueueHub(transferPort, "session-1", onResyncFolders);
  const unsubscribe = hub.subscribe({ expectedSessionId: "session-1", onEvent: vi.fn(), onError });
  const channel = commands.transferSubscribe.mock.calls[0]![1] as { onmessage: (event: unknown) => void };

  await vi.waitFor(() => expect(commands.transferGetSnapshot).toHaveBeenCalledTimes(1));

  // Multiple malformed folder frames within 1 s trigger at most one log line and one resync, never a user error.
  channel.onmessage({ kind: "folders", sessionId: "session-1", revision: "bad" });
  channel.onmessage({ kind: "pace", sessionId: "session-1", revision: 1, pace: { state: "broken" } });
  channel.onmessage({ kind: "folder_scan", sessionId: "session-1", grantId: "" });
  expect(onError).not.toHaveBeenCalled();
  expect(onResyncFolders).toHaveBeenCalledTimes(1);
  expect(commands.diagnosticsLogUi).toHaveBeenCalledTimes(1);
  expect(commands.diagnosticsLogUi).toHaveBeenCalledWith(expect.objectContaining({ level: "warn", source: "transfer" }));

  // After 1 s, another malformed frame logs and resyncs once more.
  vi.advanceTimersByTime(1000);
  channel.onmessage({ kind: "folders", sessionId: "session-1", revision: 3, changed: "not-array" });
  expect(onError).not.toHaveBeenCalled();
  expect(onResyncFolders).toHaveBeenCalledTimes(2);
  expect(commands.diagnosticsLogUi).toHaveBeenCalledTimes(2);
  unsubscribe();
});
