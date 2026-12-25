import type { DriveQueryOptions, DrivePreviewChild, DriveEntry, FilesState } from "../types";
import { applyPendingOverlay, dropResolvedUnknown } from "../../../../domain/pendingOverlay";

export function collectionOf(state: Pick<FilesState, "parentId" | "facet">) {
  return { parentId: state.parentId, facet: state.facet };
}

export function projectPending(state: FilesState, authoritative: readonly DriveEntry[]): Pick<FilesState, "items" | "pendingOverlay"> {
  const collection = collectionOf(state);
  const pendingOverlay = dropResolvedUnknown(state.pendingOverlay, authoritative, collection);
  return { pendingOverlay, items: applyPendingOverlay(authoritative, pendingOverlay, collection) };
}

function categoryRank(category: DriveEntry["category"]): number {
  switch (category) {
    case "folder": return 0;
    case "video": return 1;
    case "image": return 2;
    case "audio": return 3;
    case "doc": return 4;
    case "archive": return 5;
    case "other": return 6;
  }
}

function naturalCaseInsensitiveCmp(left: string, right: string): number {
  const a = left.toLowerCase();
  const b = right.toLowerCase();
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const da = a.charCodeAt(i) >= 48 && a.charCodeAt(i) <= 57;
    const db = b.charCodeAt(j) >= 48 && b.charCodeAt(j) <= 57;
    if (da && db) {
      let iEnd = i;
      while (iEnd < a.length && a.charCodeAt(iEnd) >= 48 && a.charCodeAt(iEnd) <= 57) iEnd += 1;
      let jEnd = j;
      while (jEnd < b.length && b.charCodeAt(jEnd) >= 48 && b.charCodeAt(jEnd) <= 57) jEnd += 1;
      const na = a.slice(i, iEnd).replace(/^0+/, "") || "0";
      const nb = b.slice(j, jEnd).replace(/^0+/, "") || "0";
      if (na.length !== nb.length) return na.length - nb.length;
      if (na !== nb) return na < nb ? -1 : 1;
      i = iEnd;
      j = jEnd;
    } else {
      if (a[i] !== b[j]) return a[i]! < b[j]! ? -1 : 1;
      i += 1;
      j += 1;
    }
  }
  return a.length - b.length;
}

function cmpNullable<T extends string | number>(a: T | null, b: T | null): number {
  if (a === b) return 0;
  if (a === null) return -1;
  if (b === null) return 1;
  return a < b ? -1 : 1;
}

export function sortDriveEntries(entries: DriveEntry[], query: DriveQueryOptions): DriveEntry[] {
  return [...entries].sort((left, right) => {
    if (query.foldersFirst && left.kind !== right.kind) {
      return left.kind === "folder" ? -1 : 1;
    }
    let ord = 0;
    if (query.sortField === "name") ord = naturalCaseInsensitiveCmp(left.name, right.name);
    else if (query.sortField === "modifiedAt") ord = cmpNullable(left.modifiedAt, right.modifiedAt);
    else ord = cmpNullable(left.sizeBytes, right.sizeBytes);
    if (query.sortDirection === "desc") ord = -ord;
    if (ord !== 0) return ord;
    const cat = categoryRank(left.category) - categoryRank(right.category);
    if (cat !== 0) return cat;
    const byName = naturalCaseInsensitiveCmp(left.name, right.name);
    if (byName !== 0) return byName;
    return left.id < right.id ? -1 : left.id > right.id ? 1 : 0;
  });
}

export function dedupeEntries(existing: readonly DriveEntry[], incoming: readonly DriveEntry[]): DriveEntry[] {
  const incomingById = new Map(incoming.map((item) => [item.id, item]));
  const seen = new Set(existing.map((item) => item.id));
  const result = existing.map((item) => incomingById.get(item.id) ?? item);
  for (const item of incoming) {
    if (!seen.has(item.id)) {
      seen.add(item.id);
      result.push(item);
    }
  }
  return result;
}

export const LOCAL_RECONCILE_CURSOR_PREFIX = "lr1:";

export function listingContinuation(cursor?: string | null): "reconcile" | "local" | "server" | null {
  if (!cursor) return null;
  if (cursor.startsWith(LOCAL_RECONCILE_CURSOR_PREFIX) || cursor.startsWith("ls1:")) return "reconcile";
  if (cursor.startsWith("lf1:") || cursor.startsWith("s1:") || /^r1:[^:]+:local:/.test(cursor)) return "local";
  return "server";
}

function samePreviewChildren(
  a?: readonly DrivePreviewChild[],
  b?: readonly DrivePreviewChild[],
): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  return a.every((item, idx) => {
    const other = b[idx]!;
    return item.id === other.id && item.category === other.category && (item.modifiedAt ?? null) === (other.modifiedAt ?? null);
  });
}

export function reconcileEntries(existing: readonly DriveEntry[], incoming: readonly DriveEntry[]): DriveEntry[] {
  const previous = new Map(existing.map((item) => [item.id, item]));
  return dedupeEntries([], incoming).map((item) => {
    const old = previous.get(item.id);
    return old
      && old.name === item.name && old.kind === item.kind && old.category === item.category
      && old.sizeBytes === item.sizeBytes && old.modifiedAt === item.modifiedAt && old.starred === item.starred
      && samePreviewChildren(old.previewChildren, item.previewChildren)
      ? old
      : item;
  });
}

