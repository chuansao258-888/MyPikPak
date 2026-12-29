import { newRequestId } from "../../domain/id";
import { isOutcomeUnknownError, isTimeoutError } from "../../domain/portError";
import type { UploadAdmission, UploadCandidate, UploadError, UploadTarget } from "../../features/uploads";
import type { AppRoute } from "../routes";

export interface UploadDraft {
  sessionId: string;
  candidates: UploadCandidate[];
  target: UploadTarget;
  requestId?: string;
  large?: boolean;
  /** Last error restored when reopening a failed submission via 查看. */
  error?: UploadError | null;
  /** Last partial/rejected admission restored when reopening via 查看. */
  admission?: UploadAdmission | null;
}

export interface FolderScanUpdate {
  grantId: string;
  files: number;
  bytes: number;
  done: boolean;
}

export type UploadRecordKind = "running" | "conflict" | "failed" | "partial" | "unknown";

export interface UploadRecord {
  key: string;
  draft: UploadDraft;
  requestId: string;
  originPage: AppRoute;
  grantIds: string[];
  startNoticeKey?: number;
  attentionNoticeId?: number;
  kind: UploadRecordKind;
  collisions?: UploadCandidate[];
  error?: UploadError | null;
  admission?: UploadAdmission | null;
}

export function isUnknownUploadError(error: UploadError): boolean {
  return isOutcomeUnknownError(error) || isTimeoutError(error);
}

/**
 * Builds the follow-up draft for a partially accepted enqueue:
 * accepted grants are dropped so they are never sent again, and a fresh
 * requestId is issued for the remaining rejected candidates.
 */
export function buildRejectedOnlyDraft(draft: UploadDraft, admission: UploadAdmission): UploadDraft {
  const rejectedIds = new Set(
    admission.items
      .filter((item) => item.errorCode !== null)
      .map((item) => item.candidate.sourceGrantId),
  );
  const candidates = draft.candidates.filter((item) => rejectedIds.has(item.sourceGrantId));
  return {
    sessionId: draft.sessionId,
    target: draft.target,
    candidates,
    requestId: newRequestId(),
    large: draft.large,
    error: null,
    admission,
  };
}

/** Deletes only the grant IDs belonging to one settled upload record. */
export function removeGrantScans(
  scans: Map<string, FolderScanUpdate>,
  grantIds: readonly string[],
): void {
  for (const id of grantIds) {
    scans.delete(id);
  }
}

export function createUploadRecord(
  draft: UploadDraft,
  requestId: string,
  originPage: AppRoute,
): UploadRecord {
  return {
    key: `upload:${requestId}`,
    draft: { ...draft, requestId },
    requestId,
    originPage,
    grantIds: draft.candidates.map((item) => item.sourceGrantId),
    kind: "running",
  };
}
