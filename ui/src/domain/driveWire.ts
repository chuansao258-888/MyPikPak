import type { DriveCategory } from "./drive";

const VALID_CATEGORIES = new Set<DriveCategory>([
  "folder",
  "video",
  "image",
  "audio",
  "doc",
  "archive",
  "other",
]);

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isDriveCategory(value: unknown): value is DriveCategory {
  return typeof value === "string" && VALID_CATEGORIES.has(value as DriveCategory);
}

export interface DriveEntryBase {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: DriveCategory;
}

export function parseDriveEntryBase(raw: unknown): DriveEntryBase | null {
  if (!isRecord(raw)) {
    return null;
  }
  if (
    typeof raw.id !== "string" ||
    raw.id.trim().length === 0 ||
    typeof raw.name !== "string" ||
    (raw.kind !== "folder" && raw.kind !== "file") ||
    !isDriveCategory(raw.category)
  ) {
    return null;
  }
  return { id: raw.id, name: raw.name, kind: raw.kind, category: raw.category };
}

/** `null` is a valid empty size; `undefined` means the field failed validation. */
export function parseSizeBytes(raw: unknown): number | null | undefined {
  if (raw === null) {
    return null;
  }
  if (typeof raw === "number" && Number.isSafeInteger(raw) && raw >= 0) {
    return raw;
  }
  return undefined;
}

/** `null` is a valid empty timestamp/text; `undefined` means the field failed validation. */
export function parseNullableText(raw: unknown): string | null | undefined {
  if (raw === null) {
    return null;
  }
  if (typeof raw === "string") {
    return raw;
  }
  return undefined;
}

/** `null` is an exhausted page; `undefined` means the cursor failed validation. */
export function parseNextCursor(raw: unknown): string | null | undefined {
  if (raw === null) {
    return null;
  }
  if (typeof raw === "string" && raw.trim().length > 0) {
    return raw;
  }
  return undefined;
}
