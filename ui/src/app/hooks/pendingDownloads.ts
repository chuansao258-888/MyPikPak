import type { DriveEntry } from "../../features/files";
import type { DrivePortError } from "../../domain/drive";

export interface PendingDownload {
  requestId: string;
  sessionId: string;
  entries: DriveEntry[];
  entryIds: string[];
  destinationKey: string;
  status: "preparing" | "notAdded" | "rejected";
  revoked: boolean;
  destinationGrant?: string;
  failures?: Array<{ entryId: string; code: string }>;
  error?: DrivePortError;
}

/** UX-01: a repeated download of the same entries dedupes on the sorted entry ids only. */
export function downloadDedupeKey(entryIds: string[]): string {
  return [...entryIds].sort().join("\u001f");
}

export function findPendingDownload(items: PendingDownload[], entryIds: string[]) {
  const key = downloadDedupeKey(entryIds);
  return items.find((item) => item.status === "preparing" && downloadDedupeKey(item.entryIds) === key);
}

export function upsertPendingDownload(items: PendingDownload[], pending: PendingDownload): PendingDownload[] {
  return [...items.filter((item) => item.requestId !== pending.requestId), pending];
}

export function revokePendingDownload(items: PendingDownload[], requestId: string): PendingDownload[] {
  return items.map((item) => item.requestId === requestId ? { ...item, revoked: true } : item);
}

export function clearPendingDownload(items: PendingDownload[], requestId: string): PendingDownload[] {
  return items.filter((item) => item.requestId !== requestId);
}

export function markPendingDownload(items: PendingDownload[], requestId: string, status: PendingDownload["status"], extra: Partial<PendingDownload> = {}): PendingDownload[] {
  return items.map((item) => item.requestId === requestId ? { ...item, ...extra, status } : item);
}

export function revokeRequestId(requests: Set<string>, requestId: string): Set<string> {
  return new Set(requests).add(requestId);
}
