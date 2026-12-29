import { expect, it, vi } from "vitest";
import { createArchiveAdapter } from "../../src/ipc/archiveAdapter";
import type { CapabilitySnapshotDto } from "../../src/ipc/generated/bindings";

const commands = vi.hoisted(() => ({
  archiveListEntries: vi.fn(),
  archiveIssueOperationId: vi.fn(),
  archiveStartExtract: vi.fn(),
  archiveGetStatus: vi.fn(),
}));

vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));

const capability = (operationId: string): CapabilitySnapshotDto["operations"][number] => ({
  operationId,
  enabled: true,
  capabilityFamily: "PK-ARCHIVE",
  status: "NOT_RUN",
  evidenceLevel: "SOURCE_CANDIDATE",
  surface: "UNDECIDED",
  implementedInModule: "M5",
});

it("passes failed archive extract state through startExtract and getStatus", async () => {
  const { archivePort, canArchive, canExtractArchive } = createArchiveAdapter({
    operations: [capability("archive.list"), capability("archive.extract")],
  });
  expect(canArchive).toBe(true);
  expect(canExtractArchive).toBe(true);

  const startInput = {
    expectedSessionId: "s-1",
    operationId: "op-1",
    archiveFileId: "arch-1",
    targetFolderId: "folder-1",
    selectedPaths: ["a.txt"],
    password: null,
  };
  commands.archiveStartExtract.mockResolvedValue({
    operationId: "op-1",
    extractId: "ext-1",
    state: "failed",
  });
  await expect(archivePort?.startExtract(startInput)).resolves.toEqual({
    operationId: "op-1",
    extractId: "ext-1",
    state: "failed",
  });

  const statusInput = { expectedSessionId: "s-1", operationId: "op-1" };
  commands.archiveGetStatus.mockResolvedValue({
    state: "completed",
    completedCount: 1,
    totalCount: 1,
    extractId: "ext-1",
    resultFolderId: "extract-folder-1",
    errorCode: null,
    progress: null,
  });
  await expect(archivePort?.getStatus(statusInput)).resolves.toEqual({
    state: "completed",
    completedCount: 1,
    totalCount: 1,
    extractId: "ext-1",
    resultFolderId: "extract-folder-1",
    errorCode: null,
    progress: null,
  });
});
