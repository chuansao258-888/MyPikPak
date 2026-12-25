import { expect, it, vi } from "vitest";
import { createTransferAdapter } from "../../src/ipc/transferAdapter";
import type { TransferEvent } from "../../src/features/transfers";
import { deferred, snapshot, task } from "./transfer-fixture";

const commands = vi.hoisted(() => ({
  transferSubscribe: vi.fn(),
  transferGetSnapshot: vi.fn(),
  transferPickDirectory: vi.fn(),
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class<T> {
    constructor(public onmessage: (event: T) => void) {}
  },
}));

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
  await vi.waitFor(() => expect(received.mock.calls.map(([event]) => event.revision)).toEqual([1, 2, 4, 5, 6]));
  unsubscribe();
  channel.onmessage(delta(7));
  expect(received).toHaveBeenCalledTimes(5);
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
