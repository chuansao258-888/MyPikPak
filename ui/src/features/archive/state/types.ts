import type {
  ArchivePage,
  ExtractStartResult,
  ExtractStatus,
} from "../../../domain/cloud";
import type { DrivePortError } from "../../../domain/drive";

export type ArchivePortError = DrivePortError;

export interface ArchiveHookContext {
  port: ArchivePort;
  sessionId: string;
  archiveFileId: string;
  archiveName: string;
  handleFailure: (raw: unknown) => ArchivePortError;
  setNotice: import("react").Dispatch<import("react").SetStateAction<{ tone: "info" | "warning" | "error"; message: string } | null>>;
  extractOperation: import("react").RefObject<string | null>;
}

export interface ArchiveListInput {
  expectedSessionId: string;
  archiveFileId: string;
  innerPath: string | null;
  password: string | null;
  cursor?: string | null;
}

export interface StartExtractInput {
  expectedSessionId: string;
  operationId: string;
  archiveFileId: string;
  targetFolderId: string | null;
  selectedPaths: string[];
  password: string | null;
}

export interface ArchivePort {
  listEntries(input: ArchiveListInput): Promise<ArchivePage>;
  issueOperationId(input: {
    expectedSessionId: string;
    archiveFileId: string;
    targetFolderId: string | null;
    selectedPaths: string[];
  }): Promise<string>;
  startExtract(input: StartExtractInput): Promise<ExtractStartResult>;
  getStatus(input: { expectedSessionId: string; operationId: string }): Promise<ExtractStatus>;
}

export type { ArchiveEntry, ArchivePage, ArchiveExtractState, ExtractStartResult, ExtractStatus } from "../../../domain/cloud";
export { archiveEntryDepth, archiveEntryName, isZipFileName } from "../../../domain/cloud";
