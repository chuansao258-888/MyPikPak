// Wire parsers for drive IPC payloads (split from reducer.ts to keep it under the 600-line cap).
import type { BreadcrumbItem } from "../../../components";
import {
  isDriveCategory,
  isRecord,
  parseDriveEntryBase,
  parseNextCursor,
  parseNullableText,
  parseSizeBytes,
} from "../../../domain/driveWire";
import { parsePortError } from "../../../domain/portError";
import type {
  DriveCategory,
  DriveEntryDetail,
  DrivePreviewChild,
  DriveEntry,
  DriveListOutput,
  DrivePortError,
} from "./types";

export function parseDrivePortError(raw: unknown): DrivePortError {
  return parsePortError(raw, { code: "drive_error", messageKey: "drive.load_failed" });
}

function parsePreviewChildren(raw: unknown): DrivePreviewChild[] | undefined {
  if (!Array.isArray(raw)) {
    return undefined;
  }
  const result: DrivePreviewChild[] = [];
  for (const item of raw) {
    if (!isRecord(item)) {
      continue;
    }
    if (
      typeof item.id !== "string" ||
      item.id.trim().length === 0 ||
      !isDriveCategory(item.category)
    ) {
      continue;
    }
    let modifiedAt: string | null;
    if (item.modifiedAt === undefined || item.modifiedAt === null) {
      modifiedAt = null;
    } else if (typeof item.modifiedAt === "string") {
      modifiedAt = item.modifiedAt;
    } else {
      continue;
    }
    result.push({
      id: item.id,
      category: item.category as DriveCategory,
      modifiedAt,
    });
    if (result.length >= 3) {
      break;
    }
  }
  return result.length > 0 ? result : undefined;
}

function parseDriveEntry(raw: unknown): DriveEntry | null {
  const base = parseDriveEntryBase(raw);
  if (!base || !isRecord(raw) || typeof raw.starred !== "boolean") {
    return null;
  }

  const sizeBytes = parseSizeBytes(raw.sizeBytes);
  if (sizeBytes === undefined) {
    return null;
  }

  const modifiedAt = parseNullableText(raw.modifiedAt);
  if (modifiedAt === undefined) {
    return null;
  }

  const previewChildren = parsePreviewChildren(raw.previewChildren);

  return {
    ...base,
    sizeBytes,
    modifiedAt,
    starred: raw.starred,
    ...(previewChildren ? { previewChildren } : {}),
  };
}

export function parseDriveListOutput(raw: unknown): DriveListOutput | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) {
    return null;
  }
  const nextCursor = parseNextCursor(raw.nextCursor);
  if (nextCursor === undefined) {
    return null;
  }

  const parsedItems: DriveEntry[] = [];
  for (const item of raw.items) {
    const entry = parseDriveEntry(item);
    if (!entry) {
      return null;
    }
    parsedItems.push(entry);
  }

  return {
    items: parsedItems,
    nextCursor,
  };
}

export function parseDriveDetail(raw: unknown): DriveEntryDetail | null {
  if (!isRecord(raw) || !Array.isArray(raw.locationPath)) return null;
  const entry = parseDriveEntry(raw);
  if (!entry) return null;
  const createdAt = parseNullableText(raw.createdAt);
  if (createdAt === undefined) return null;
  const locationPath: BreadcrumbItem[] = [];
  for (const [index, crumb] of raw.locationPath.entries()) {
    if (!isRecord(crumb) || typeof crumb.name !== "string") return null;
    if (index === 0 ? crumb.id !== null : typeof crumb.id !== "string" || !crumb.id.trim()) return null;
    locationPath.push({ id: crumb.id as string | null, name: crumb.name });
  }
  if (locationPath.length === 0) return null;
  let folderStats = null;
  if (raw.folderStats !== null) {
    if (!isRecord(raw.folderStats)) return null;
    const { folderCount, fileCount, totalSizeBytes, partial } = raw.folderStats;
    if (typeof folderCount !== "number" || typeof fileCount !== "number"
      || !Number.isSafeInteger(folderCount) || !Number.isSafeInteger(fileCount)
      || folderCount < 0 || fileCount < 0) return null;
    const resolvedSize = totalSizeBytes === undefined ? 0 : totalSizeBytes;
    if (typeof resolvedSize !== "number" || !Number.isSafeInteger(resolvedSize) || resolvedSize < 0) return null;
    if (partial !== undefined && typeof partial !== "boolean") return null;
    folderStats = { folderCount, fileCount, totalSizeBytes: resolvedSize, partial: Boolean(partial) };
  }
  if (raw.addSource !== undefined && raw.addSource !== null && typeof raw.addSource !== "string") return null;
  if (raw.sourceLink !== undefined && raw.sourceLink !== null && typeof raw.sourceLink !== "string") return null;
  return {
    ...entry,
    locationPath,
    createdAt,
    folderStats,
    addSource: typeof raw.addSource === "string" ? raw.addSource : null,
    sourceLink: typeof raw.sourceLink === "string" ? raw.sourceLink : null,
  };
}
