import { portErrorCode } from "./portError";

/** SPC-B01/B04: the only place the page names a quota refusal code. */
export const DRIVE_SPACE_CODES = [
  "drive_space_full",
  "traffic_quota_reached",
  "daily_task_limit",
] as const;

export type DriveSpaceCode = (typeof DRIVE_SPACE_CODES)[number];

/** SPC-B04: the message key of each refusal, for the shared error tables. */
export const DRIVE_SPACE_MESSAGE_KEYS: Record<DriveSpaceCode, string> = {
  drive_space_full: "drive.space_full",
  traffic_quota_reached: "drive.traffic_quota",
  daily_task_limit: "drive.daily_limit",
};

export interface SpaceQuota {
  usedBytes: number;
  totalBytes: number;
}

function codeOf(raw: unknown): string | null {
  if (typeof raw === "string") return raw.length > 0 ? raw : null;
  return portErrorCode(raw);
}

/** The quota refusal a port failure or a task row carries, else null. */
export function driveSpaceCode(raw: unknown): DriveSpaceCode | null {
  const code = codeOf(raw);
  return DRIVE_SPACE_CODES.find((known) => known === code) ?? null;
}

/** True only for the refusal that says the drive itself has no room left. */
export function isSpaceFull(raw: unknown): boolean {
  return driveSpaceCode(raw) === "drive_space_full";
}

export interface SpaceShortfall {
  freeBytes: number;
  shortfallBytes: number;
}

/**
 * SPC-B05: how far a known total exceeds the free space. Null when the size or
 * the quota is unknown, or when everything fits — the hint never blocks.
 */
// reuse-ignore: SPC-B05 pure shortfall calculation; SpaceShortfallHint only renders its result
export function spaceShortfall(
  needBytes: number | null | undefined,
  quota: SpaceQuota | null | undefined,
): SpaceShortfall | null {
  if (typeof needBytes !== "number" || !Number.isFinite(needBytes) || needBytes <= 0) return null;
  if (!quota || !Number.isFinite(quota.usedBytes) || !Number.isFinite(quota.totalBytes) || !(quota.totalBytes > 0)) return null;
  const freeBytes = Math.max(0, quota.totalBytes - quota.usedBytes);
  if (needBytes <= freeBytes) return null;
  return { freeBytes, shortfallBytes: needBytes - freeBytes };
}

/** SPC-B05: the sum of the chosen sizes, or null while any of them is unknown. */
export function knownTotalBytes(sizes: readonly (number | null | undefined)[]): number | null {
  let total = 0;
  for (const size of sizes) {
    if (size === null || size === undefined || !Number.isFinite(size) || size < 0) return null;
    total += size;
  }
  return total;
}