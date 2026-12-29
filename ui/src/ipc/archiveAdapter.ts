import type { ArchivePort } from "../features/archive";
import { callIpc, hasCapability } from "./client";
import { commands } from "./commands";
import { type CapabilitySnapshotDto } from "./generated/bindings";

export function createArchiveAdapter(
  capabilities: CapabilitySnapshotDto,
): { archivePort?: ArchivePort; canArchive: boolean; canExtractArchive: boolean } {
  const canArchive = hasCapability(capabilities, "archive.list");
  const canExtractArchive = hasCapability(capabilities, "archive.extract");
  if (!canArchive) return { canArchive, canExtractArchive };

  const archivePort: ArchivePort = {
    listEntries: (input) => callIpc("archive_list_entries", () => commands.archiveListEntries(input)).then((dto) => ({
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
    issueOperationId: (input) => callIpc("archive_issue_operation_id", () => commands.archiveIssueOperationId(input)).then(
      (dto) => dto.operationId,
    ),
    startExtract: (input) => callIpc("archive_start_extract", () => commands.archiveStartExtract(input)).then((dto) => ({
      operationId: dto.operationId,
      extractId: dto.extractId ?? null,
      state: dto.state,
    })),
    getStatus: (input) => callIpc("archive_get_status", () => commands.archiveGetStatus(input)).then((dto) => ({
      state: dto.state,
      completedCount: dto.completedCount,
      totalCount: dto.totalCount,
      extractId: dto.extractId ?? null,
      resultFolderId: dto.resultFolderId ?? null,
      errorCode: dto.errorCode ?? null,
      progress: dto.progress ?? null,
    })),
  };
  return { archivePort, canArchive, canExtractArchive };
}
