import { beforeEach, describe, expect, it, vi } from "vitest";
import { createUploadAdapter } from "../../src/ipc/uploadAdapter";

const invoke = vi.hoisted(() => vi.fn());
const commands = vi.hoisted(() => ({
  diagnosticsLogUi: vi.fn(async () => undefined),
  transferPickUploadSources: vi.fn(),
  transferEnqueueUpload: vi.fn(),
  transferReconcileUpload: vi.fn(),
  transferUploadFolders: (input: unknown) => invoke("transfer_upload_folders", { input }),
  transferUploadFolderControl: (input: unknown) => invoke("transfer_upload_folder_control", { input }),
  transferUploadFolderFiles: (input: unknown) => invoke("transfer_upload_folder_files", { input }),
  transferUploadFolderFailures: (input: unknown) => invoke("transfer_upload_folder_failures", { input }),
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));

const caps = {
  operations: [
    {
      operationId: "transfer.upload.enqueue",
      capabilityFamily: "transfer",
      surface: "desktop",
      evidenceLevel: "confirmed",
      status: "confirmed",
      implementedInModule: "m5a",
      enabled: true,
    },
    {
      operationId: "transfer.upload.result",
      capabilityFamily: "transfer",
      surface: "desktop",
      evidenceLevel: "confirmed",
      status: "confirmed",
      implementedInModule: "m5a",
      enabled: true,
    },
  ],
} as unknown as Parameters<typeof createUploadAdapter>[0];

const sampleJob = {
  jobId: "job-1",
  position: 1,
  name: "套图 001",
  targetFolderId: "dir-1",
  targetLabel: "云盘/套图",
  state: "running",
  reason: null,
  filesTotal: 800,
  bytesTotal: 420_000_000,
  filesDone: 100,
  bytesDone: 52_000_000,
  filesFailed: 0,
  filesSkipped: 0,
  sending: false,
  speedBps: 6_000_000,
  createdAtMs: 1_766_700_000_000,
  completedAtMs: null,
};

const sampleSnapshot = {
  revision: 3,
  jobs: [sampleJob],
  pace: { state: "open", reason: null, resumesAtMs: null },
  total: {
    foldersTotal: 1,
    foldersDone: 0,
    filesTotal: 800,
    filesDone: 100,
    filesFailed: 0,
    bytesTotal: 420_000_000,
    bytesDone: 52_000_000,
    speedBps: 6_000_000,
    secondsLeft: 120,
  },
};

describe("lup_upload_adapter_contract", () => {
  beforeEach(() => {
    invoke.mockReset();
    commands.transferEnqueueUpload.mockReset();
  });

  it("lc106_upload_folder_files_passes_the_window", async () => {
    const port = createUploadAdapter(caps).folderJobsPort!;
    const input = { expectedSessionId: "s1", jobId: "j1", filter: "all" as const, offset: 2, limit: 10, fresh: true };
    const page = { sourceReadable: true, total: 1, counts: { sending: 1, waiting: 0, done: 0, failed: 0 }, items: [{ path: "a", sizeBytes: 10, state: "sending", bytesDone: 3, speedBps: 1, reason: null }] };
    invoke.mockResolvedValueOnce(page);
    await expect(port.listUploadFolderFiles!(input)).resolves.toEqual(page);
    expect(invoke).toHaveBeenCalledWith("transfer_upload_folder_files", { input });
    invoke.mockResolvedValueOnce({ ...page, counts: { ...page.counts, sending: -1 } });
    await expect(port.listUploadFolderFiles!(input)).rejects.toMatchObject({ code: "transfer_invalid_response" });
  });

  it("lup_wire_adapter_calls_section_9_commands_and_validates_payloads", async () => {
    const { uploadPort, folderJobsPort } = createUploadAdapter(caps);
    expect(uploadPort).toBeDefined();
    expect(folderJobsPort).toBeDefined();

    invoke.mockResolvedValueOnce(sampleSnapshot);
    await expect(folderJobsPort!.getUploadFolders({ expectedSessionId: "s1" })).resolves.toEqual(sampleSnapshot);
    expect(invoke).toHaveBeenLastCalledWith("transfer_upload_folders", { input: { expectedSessionId: "s1" } });

    invoke.mockResolvedValueOnce(sampleSnapshot);
    await expect(folderJobsPort!.controlUploadFolders({
      expectedSessionId: "s1",
      jobIds: ["job-1"],
      action: "pause",
    })).resolves.toEqual(sampleSnapshot);
    expect(invoke).toHaveBeenLastCalledWith("transfer_upload_folder_control", {
      input: { expectedSessionId: "s1", jobIds: ["job-1"], action: "pause" },
    });

    invoke.mockResolvedValueOnce({
      items: [{ taskId: "t1", relativePath: "a.jpg", reason: "source_missing" }],
      nextCursor: "100",
    });
    await expect(folderJobsPort!.listUploadFolderFailures({
      expectedSessionId: "s1",
      jobId: "job-1",
      cursor: null,
    })).resolves.toEqual({
      items: [{ taskId: "t1", relativePath: "a.jpg", reason: "source_missing" }],
      nextCursor: "100",
    });
    expect(invoke).toHaveBeenLastCalledWith("transfer_upload_folder_failures", {
      input: { expectedSessionId: "s1", jobId: "job-1", cursor: null },
    });

    // transfer_enqueue_upload validates optional `folders` alongside `items`.
    commands.transferEnqueueUpload.mockResolvedValueOnce({
      requestId: "r1",
      items: [],
      folders: [sampleJob],
      acceptedCount: 1,
      rejectedCount: 0,
      expandedFileCount: 800,
      emptyDirectoryCount: 0,
    });
    const admission = await uploadPort!.enqueueUpload({
      expectedSessionId: "s1",
      requestId: "r1",
      sourceGrantIds: ["g1"],
      targetFolderId: "dir-1",
    });
    expect(admission.folders).toEqual([sampleJob]);
  });

  it("lup_wire_adapter_rejects_malformed_unknown_payloads", async () => {
    const { uploadPort, folderJobsPort } = createUploadAdapter(caps);
    invoke.mockResolvedValueOnce({ jobs: "not-an-array" });
    await expect(folderJobsPort!.getUploadFolders({ expectedSessionId: "s1" }))
      .rejects.toMatchObject({ code: "transfer_invalid_response" });

    // LUP-B36: missing revision on snapshot or null control answer is rejected.
    invoke.mockResolvedValueOnce({ jobs: [], pace: sampleSnapshot.pace, total: sampleSnapshot.total });
    await expect(folderJobsPort!.getUploadFolders({ expectedSessionId: "s1" }))
      .rejects.toMatchObject({ code: "transfer_invalid_response" });

    invoke.mockResolvedValueOnce(null);
    await expect(folderJobsPort!.controlUploadFolders({
      expectedSessionId: "s1",
      jobIds: [],
      action: "pause",
    })).rejects.toMatchObject({ code: "transfer_invalid_response" });

    invoke.mockResolvedValueOnce({ items: [{ taskId: "" }] });
    await expect(folderJobsPort!.listUploadFolderFailures({
      expectedSessionId: "s1",
      jobId: "job-1",
      cursor: null,
    })).rejects.toMatchObject({ code: "transfer_invalid_response" });

    commands.transferEnqueueUpload.mockResolvedValueOnce({
      requestId: "r1",
      items: [],
      folders: [{ jobId: 123 }],
      acceptedCount: 0,
      rejectedCount: 0,
      expandedFileCount: 0,
      emptyDirectoryCount: 0,
    });
    await expect(uploadPort!.enqueueUpload({
      expectedSessionId: "s1",
      requestId: "r1",
      sourceGrantIds: ["g1"],
      targetFolderId: null,
    })).rejects.toMatchObject({ code: "transfer_invalid_response" });
  });

  it("lupui2_5_nullable_failure_reason_normalizes_to_file_failed", async () => {
    const { folderJobsPort } = createUploadAdapter(caps);
    invoke.mockResolvedValueOnce({
      items: [
        { taskId: "u-1", relativePath: "a.jpg", reason: null },
        { taskId: "u-2", relativePath: "b.jpg", reason: "missing_after_retry" },
      ],
      nextCursor: null,
    });
    await expect(folderJobsPort!.listUploadFolderFailures({
      expectedSessionId: "s1",
      jobId: "job-1",
      cursor: null,
    })).resolves.toEqual({
      items: [
        { taskId: "u-1", relativePath: "a.jpg", reason: "file_failed" },
        { taskId: "u-2", relativePath: "b.jpg", reason: "missing_after_retry" },
      ],
      nextCursor: null,
    });
  });
});
