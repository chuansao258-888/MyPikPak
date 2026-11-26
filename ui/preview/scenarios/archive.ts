import type {
  ArchiveEntry,
  ArchivePort,
  ExtractStartResult,
  ExtractStatus,
} from "../../src/features/archive";
import entriesFixture from "../../../specs/fixtures/archive/entries.tsv?raw";

interface FixtureRow {
  account: string;
  archiveId: string;
  archiveName: string;
  encrypted: boolean;
  parent: string;
  path: string;
  isDirectory: boolean;
  sizeBytes: number;
  modifiedAt: string | null;
}

const ROOT_PARENT = "__root__";

const fixtureRows: FixtureRow[] = entriesFixture.trimEnd().split(/\r?\n/).slice(1).map((line) => {
  const [account, archiveId, archiveName, encrypted, parent, path, kind, size, modified] = line.split("\t");
  return {
    account: account!,
    archiveId: archiveId!,
    archiveName: archiveName!,
    encrypted: encrypted === "1",
    parent: parent!,
    path: path!,
    isDirectory: kind === "folder",
    sizeBytes: Number(size),
    modifiedAt: modified ? modified : null,
  };
});

const PAGE_SIZE = 4;
const PASSWORD = "synthetic-pass";

const passwordRequired = { code: "archive_password_required", messageKey: "archive.password_required", retry: "manual" } as const;
const passwordIncorrect = { code: "archive_password_incorrect", messageKey: "archive.password_incorrect", retry: "manual" } as const;
const requestConflict = { code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" } as const;
const notFound = { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" } as const;

interface ExtractRecord {
  archiveFileId: string;
  targetFolderId: string | null;
  selectedPaths: string[];
  polls: number;
}

export function createSyntheticArchive(accountFor: (sessionId: string) => string): ArchivePort {
  const operations = new Map<string, ExtractRecord>();
  let sequence = 0;

  const group = (expectedSessionId: string, archiveFileId: string) => {
    const account = accountFor(expectedSessionId);
    const rows = fixtureRows.filter((row) => row.account === account && row.archiveId === archiveFileId);
    if (rows.length === 0) throw notFound;
    return rows;
  };

  return {
    async listEntries({ expectedSessionId, archiveFileId, innerPath, password, cursor }) {
      const rows = group(expectedSessionId, archiveFileId);
      const encrypted = rows.some((row) => row.encrypted);
      if (encrypted && password === null) throw passwordRequired;
      if (encrypted && password !== PASSWORD) throw passwordIncorrect;
      const parent = innerPath ?? ROOT_PARENT;
      const children = rows.filter((row) => row.parent === parent);
      if (children.length === 0 && parent !== ROOT_PARENT) throw notFound;
      const start = cursor ? Number(cursor) : 0;
      const end = start + PAGE_SIZE;
      const entries: ArchiveEntry[] = children.slice(start, end).map((row) => ({
        path: row.path,
        isDirectory: row.isDirectory,
        sizeBytes: row.sizeBytes,
        modifiedAt: row.modifiedAt,
      }));
      return {
        archiveName: rows[0]!.archiveName,
        encrypted,
        passwordRequired: encrypted,
        usesDefaultDestination: false,
        entries,
        nextCursor: end < children.length ? String(end) : null,
      };
    },

    async issueOperationId({ expectedSessionId, archiveFileId, targetFolderId }) {
      group(expectedSessionId, archiveFileId);
      sequence += 1;
      const operationId = `preview-extract-${sequence}`;
      operations.set(operationId, { archiveFileId, targetFolderId, selectedPaths: [], polls: 0 });
      return operationId;
    },

    async startExtract({
      expectedSessionId,
      operationId,
      archiveFileId,
      targetFolderId,
      selectedPaths,
      password,
    }): Promise<ExtractStartResult> {
      const rows = group(expectedSessionId, archiveFileId);
      if (rows.some((row) => row.encrypted) && password !== PASSWORD) {
        throw password === null ? passwordRequired : passwordIncorrect;
      }
      const record = operations.get(operationId);
      if (!record || record.archiveFileId !== archiveFileId || record.targetFolderId !== targetFolderId) {
        throw requestConflict;
      }
      record.selectedPaths = [...selectedPaths];
      return { operationId, extractId: `preview-extract-job-${operationId}`, state: "extracting" };
    },

    async getStatus({ expectedSessionId, operationId }): Promise<ExtractStatus> {
      accountFor(expectedSessionId);
      const record = operations.get(operationId);
      if (!record) throw requestConflict;
      record.polls += 1;
      if (record.polls < 2) {
        return { state: "extracting", completedCount: 0, totalCount: record.selectedPaths.length, extractId: null };
      }
      return {
        state: "completed",
        completedCount: record.selectedPaths.length,
        totalCount: record.selectedPaths.length,
        extractId: `preview-extract-job-${operationId}`,
      };
    },
  };
}
