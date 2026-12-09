import type { ShareRecord } from "./types";

/** SHR-UI-R7 status wording: never colour alone. */
export function shareStatusLabel(record: ShareRecord): string {
  if (record.status === "revoked") return "已取消分享";
  if (record.status === "expired") return "分享已过期";
  return record.expirationDisplayLabel ?? "永久有效";
}
