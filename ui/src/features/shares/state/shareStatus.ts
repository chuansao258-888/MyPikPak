import { shares } from "../../../locales/zh-CN/shares";
import type { ShareRecord, ShareStatus } from "./types";

/** FB-14/15: only an active share exposes a usable link (domain `is_valid_link`). */
export function isValidShareLink(status: ShareStatus): boolean {
  return status === "active";
}

const fallbackLabels: Record<Exclude<ShareStatus, "active">, string> = {
  expired: shares.status.expired,
  deleted: shares.status.deleted,
  revoked: shares.status.revoked,
  auditing: shares.status.auditing,
  sensitiveResource: shares.status.sensitiveResource,
  sensitiveWord: shares.status.sensitiveWord,
  maxRestoreCount: shares.status.maxRestoreCount,
  notFound: shares.status.notFound,
  prohibited: shares.status.prohibited,
};

/** SHR-UI-R7 status wording: never colour alone; official server text wins. */
export function shareStatusLabel(record: ShareRecord): string {
  if (record.status === "active") return record.expirationDisplayLabel ?? shares.status.forever;
  const serverLabel = record.statusLabel?.trim();
  if (serverLabel) return serverLabel;
  return fallbackLabels[record.status];
}
