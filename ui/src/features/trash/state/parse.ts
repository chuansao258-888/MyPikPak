// Wire parsers for trash IPC payloads (split from reducer.ts to keep it under the 600-line cap).
import {
  isRecord,
  parseDriveEntryBase,
  parseNextCursor,
  parseNullableText,
  parseSizeBytes,
} from "../../../domain/driveWire";
import type { DrivePortError } from "../../../domain/drive";
import { parsePortError } from "../../../domain/portError";
import type { TrashEntry, TrashListOutput } from "./types";

export function parseTrashPortError(raw: unknown): DrivePortError {
  return parsePortError(raw, { code: "trash_error", messageKey: "trash.load_failed" });
}

function parseTrashEntry(raw: unknown): TrashEntry | null {
  const base = parseDriveEntryBase(raw);
  if (!base || !isRecord(raw)) {
    return null;
  }

  const sizeBytes = parseSizeBytes(raw.sizeBytes);
  if (sizeBytes === undefined) {
    return null;
  }

  const deletedAt = parseNullableText(raw.deletedAt);
  if (deletedAt === undefined) {
    return null;
  }

  const optionalStringOrNull = (value: unknown): string | null => {
    if (value === null) return null;
    return typeof value === "string" ? value : null;
  };

  return {
    ...base,
    sizeBytes,
    deletedAt,
    originalParentId: optionalStringOrNull(raw.originalParentId),
    originalPathLabel: typeof raw.originalPathLabel === "string" ? raw.originalPathLabel : "",
    retentionLabel: optionalStringOrNull(raw.retentionLabel),
  };
}

export function parseTrashListOutput(raw: unknown): TrashListOutput | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) {
    return null;
  }
  const nextCursor = parseNextCursor(raw.nextCursor);
  if (nextCursor === undefined) {
    return null;
  }
  if (
    typeof raw.discoveredTotalCount !== "number" ||
    !Number.isSafeInteger(raw.discoveredTotalCount) ||
    raw.discoveredTotalCount < 0 ||
    typeof raw.scopeEpoch !== "number" ||
    !Number.isSafeInteger(raw.scopeEpoch)
  ) {
    return null;
  }

  const parsedItems: TrashEntry[] = [];
  for (const item of raw.items) {
    const entry = parseTrashEntry(item);
    if (!entry) {
      return null;
    }
    parsedItems.push(entry);
  }

  return {
    items: parsedItems,
    nextCursor,
    discoveredTotalCount: raw.discoveredTotalCount,
    scopeEpoch: raw.scopeEpoch,
  };
}
