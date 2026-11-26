import type { ArchivePort } from "../features/archive";
import { callIpc } from "./client";
import { commands, type CapabilitySnapshotDto } from "./generated/bindings";

export function createArchiveAdapter(
  capabilities: CapabilitySnapshotDto,
): { archivePort?: ArchivePort; canArchive: boolean; canExtractArchive: boolean } {
  const enabled = (id: string) => capabilities.operations.some((operation) =>
    operation.operationId === id && operation.enabled);
  const canArchive = enabled("archive.list");
  const canExtractArchive = enabled("archive.extract");
  if (!canArchive) return { canArchive, canExtractArchive };

  const archivePort: ArchivePort = {
    listEntries: (input) => callIpc(() => commands.archiveListEntries(input)).then((dto) => ({
      archiveName: dto.archiveName,
      encrypted: dto.encrypted,
      passwordRequired: dto.passwordRequired,
      usesDefaultDestination: dto.usesDefaultDestination,
      entries: dto.entries.map((entry) => ({
        path: entry.path,
        isDirectory: entry.isDirectory,
        sizeBytes: entry.sizeBytes,
        modifiedAt: entry.modifiedAt ?? null,
      })),
      nextCursor: dto.nextCursor ?? null,
    })),
    issueOperationId: (input) => callIpc(() => commands.archiveIssueOperationId(input)).then(
      (dto) => dto.operationId,
    ),
    startExtract: (input) => callIpc(() => commands.archiveStartExtract(input)).then((dto) => ({
      operationId: dto.operationId,
      extractId: dto.extractId ?? null,
      state: dto.state,
    })),
    getStatus: (input) => callIpc(() => commands.archiveGetStatus(input)).then((dto) => ({
      state: dto.state,
      completedCount: dto.completedCount,
      totalCount: dto.totalCount,
      extractId: dto.extractId ?? null,
    })),
  };
  return { archivePort, canArchive, canExtractArchive };
}
