import { shares } from "../../../locales/zh-CN/shares";
import type { ShareRecord, ShareStatus } from "./types";

/** FB-14/15: only an active share exposes a usable link (domain `is_valid_link`). */
export function isValidShareLink(status: ShareStatus): boolean {
  return status === "active";
}

const knownLabels: Record<Exclude<ShareStatus, "active">, string> = {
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

/** LC-72 / SHR-UI-R7: every known status uses the own Chinese label; server text stands only for an unknown status. */
export function shareStatusLabel(record: ShareRecord): string {
  if (record.status === "active") return record.expirationDisplayLabel ?? shares.status.forever;
  if (Object.prototype.hasOwnProperty.call(knownLabels, record.status)) return knownLabels[record.status];
  return record.statusLabel?.trim() || "";
}
