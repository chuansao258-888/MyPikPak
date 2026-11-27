// Wire parsers for drive IPC payloads (split from reducer.ts to keep it under the 600-line cap).
import type { BreadcrumbItem } from "../../../components";
import type {
  DriveCategory,
  DriveEntryDetail,
  DrivePreviewChild,
  DriveEntry,
  DriveListOutput,
  DrivePortError,
} from "./types";

const VALID_CATEGORIES = new Set<DriveCategory>([
  "folder",
  "video",
  "image",
  "audio",
  "doc",
  "archive",
  "other",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function parseDrivePortError(raw: unknown): DrivePortError {
  if (!isRecord(raw)) {
    return {
      code: "drive_error",
      messageKey: "drive.load_failed",
      retry: "manual",
    };
  }
  const code = typeof raw.code === "string" && raw.code.length > 0 ? raw.code : "drive_error";
  const messageKey =
    typeof raw.messageKey === "string" && raw.messageKey.length > 0
      ? raw.messageKey
      : "drive.load_failed";
  const retry =
    raw.retry === "none" || raw.retry === "manual" || raw.retry === "reconcile"
      ? raw.retry
      : "manual";
  const operationId = typeof raw.operationId === "string" ? raw.operationId : undefined;
  return operationId ? { code, messageKey, retry, operationId } : { code, messageKey, retry };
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
      typeof item.category !== "string" ||
      !VALID_CATEGORIES.has(item.category as DriveCategory)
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
  if (!isRecord(raw)) {
    return null;
  }
  if (
    typeof raw.id !== "string" ||
    raw.id.trim().length === 0 ||
    typeof raw.name !== "string" ||
    (raw.kind !== "folder" && raw.kind !== "file") ||
    typeof raw.category !== "string" ||
    !VALID_CATEGORIES.has(raw.category as DriveCategory) ||
    typeof raw.starred !== "boolean"
  ) {
    return null;
  }

  let sizeBytes: number | null;
  if (raw.sizeBytes === null) {
    sizeBytes = null;
  } else if (typeof raw.sizeBytes === "number" && Number.isSafeInteger(raw.sizeBytes) && raw.sizeBytes >= 0) {
    sizeBytes = raw.sizeBytes;
  } else {
    return null;
  }

  let modifiedAt: string | null;
  if (raw.modifiedAt === null) {
    modifiedAt = null;
  } else if (typeof raw.modifiedAt === "string") {
    modifiedAt = raw.modifiedAt;
  } else {
    return null;
  }

  const previewChildren = parsePreviewChildren(raw.previewChildren);

  return {
    id: raw.id,
    name: raw.name,
    kind: raw.kind,
    category: raw.category as DriveCategory,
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
  if (raw.nextCursor !== null && typeof raw.nextCursor !== "string") {
    return null;
  }
  if (typeof raw.nextCursor === "string" && raw.nextCursor.trim().length === 0) {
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
    nextCursor: raw.nextCursor,
  };
}

export function parseDriveDetail(raw: unknown): DriveEntryDetail | null {
  if (!isRecord(raw) || !Array.isArray(raw.locationPath)) return null;
  const entry = parseDriveEntry(raw);
  if (!entry || (raw.createdAt !== null && typeof raw.createdAt !== "string")) return null;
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
    createdAt: raw.createdAt,
    folderStats,
    addSource: typeof raw.addSource === "string" ? raw.addSource : null,
    sourceLink: typeof raw.sourceLink === "string" ? raw.sourceLink : null,
  };
}
