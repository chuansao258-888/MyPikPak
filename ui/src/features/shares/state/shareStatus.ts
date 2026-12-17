import { shares } from "../../../locales/zh-CN/shares";
import type { ShareRecord } from "./types";

/** SHR-UI-R7 status wording: never colour alone. */
export function shareStatusLabel(record: ShareRecord): string {
  if (record.status === "revoked") return shares.status.revoked;
  if (record.status === "expired") return shares.status.expired;
  return record.expirationDisplayLabel ?? shares.status.forever;
}
