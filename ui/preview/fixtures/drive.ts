import type { DriveCategory, DriveEntry, DriveEntryDetail, DriveListInput } from "../../src/features/files";
import { sortDriveEntries } from "../../src/features/files/state/reducer/helpers";
import { rawFixtures } from "./sources";

export const driveFixtures = rawFixtures.driveEntries.trimEnd().split(/\r?\n/).map((line) => {
  const [account, parent, id, name, category, size, time, starred] = line.split("\t");
  const entry: DriveEntry = {
    id: id!, name: name!, kind: category === "folder" ? "folder" : "file",
    category: category as DriveCategory, sizeBytes: size ? Number(size) : null,
    modifiedAt: time || null, starred: starred === "1",
  };
  return { account, parent: parent === "__root__" ? null : parent!, entry };
});

/** Developer-only duplicate-finder scenario records; never added to shared fixtures. */
export const duplicatePreviewDriveFixtures: { account: string; parent: string | null; entry: DriveEntry & { contentHash: string } }[] = ["duplicate-a", "duplicate-b"].map((id, index) => ({
  account: "synthetic-a",
  parent: null,
  entry: {
    id,
    name: `重复视频 ${index === 0 ? "A" : "B"}.mp4`,
    kind: "file" as const,
    category: "video" as DriveCategory,
    sizeBytes: 8_388_608,
    modifiedAt: "2026-12-01T00:00:00Z",
    starred: index === 0,
    contentHash: "preview-gcid-duplicate",
  } as DriveEntry & { contentHash: string },
}));
duplicatePreviewDriveFixtures.push(
  ...["duplicate-folder-a", "duplicate-folder-b"].map((id) => ({
    account: "synthetic-a", parent: "fixture-folder-travel", entry: {
      id, name: `${id.endsWith("a") ? "旅行原片" : "旅行副本"}.jpg`, kind: "file" as const,
      category: "image" as DriveCategory, sizeBytes: 4_194_304, modifiedAt: "2026-11-30T00:00:00Z", starred: false,
      contentHash: "preview-folder-gcid-duplicate",
    } as DriveEntry & { contentHash: string },
  })),
);

export function directoryEntries(account: string, query: DriveListInput, geometry: boolean, records = driveFixtures) {
  const rows = records.filter((record) => record.account === account);
  if (query.parentId !== null && !rows.some(({ entry }) => entry.id === query.parentId && entry.kind === "folder")) return null;
  const entries = rows.filter((row) => row.parent === query.parentId).map((row) => {
    if (row.entry.kind !== "folder") return row.entry;
    const previewChildren = rows
      .filter((child) => child.parent === row.entry.id && child.entry.kind === "file"
        && (child.entry.category === "image" || child.entry.category === "video"))
      .slice(0, 3)
      .map((child) => ({
        id: child.entry.id,
        category: child.entry.category,
        modifiedAt: child.entry.modifiedAt,
      }));
    return previewChildren.length > 0 ? { ...row.entry, previewChildren } : row.entry;
  });
  if (geometry && (query.filterCategory ?? "all") === "all" && query.sortField === "modifiedAt"
    && query.sortDirection === "desc" && query.foldersFirst
    && (query.parentId === null || query.parentId === "fixture-folder-travel")) {
    return entries.slice(0, 4);
  }
  const filtered = entries.filter((entry) => {
    switch (query.filterCategory) {
      case "folder": return entry.kind === "folder";
      case "file": return entry.kind === "file";
      case "video": return entry.category === "video";
      default: return true;
    }
  });
  // Same order as the host (crates/domain/src/drive_sort.rs): equal dates by category and natural name.
  return sortDriveEntries(filtered, {
    filterCategory: query.filterCategory ?? "all", sortField: query.sortField ?? "modifiedAt",
    sortDirection: query.sortDirection ?? "desc", foldersFirst: query.foldersFirst ?? true,
  });
}

export function fixtureEntries(account: string, records = driveFixtures): DriveEntry[] {
  return records.filter((record) => record.account === account).map((record) => record.entry);
}

export function folderFiles(account: string, folderId: string, records = driveFixtures): DriveEntry[] {
  const rows = records.filter((record) => record.account === account);
  const files: DriveEntry[] = [];
  const queue = [folderId];
  while (queue.length > 0) {
    const parent = queue.shift()!;
    for (const row of rows.filter((record) => record.parent === parent)) {
      if (row.entry.kind === "folder") queue.push(row.entry.id);
      else files.push(row.entry);
    }
  }
  return files;
}

export function entryDetails(account: string, id: string, records = driveFixtures): DriveEntryDetail | null {
  const rows = records.filter((row) => row.account === account);
  const match = rows.find((row) => row.entry.id === id);
  if (!match) return null;
  const locationPath: DriveEntryDetail["locationPath"] = [];
  let parent = match.parent;
  while (parent !== null) {
    const ancestor = rows.find((row) => row.entry.id === parent);
    if (!ancestor) return null;
    locationPath.unshift({ id: ancestor.entry.id, name: ancestor.entry.name });
    parent = ancestor.parent;
  }
  locationPath.unshift({ id: null, name: "全部文件" });
  const children = rows.filter((row) => row.parent === id);
  const folderCount = children.filter((row) => row.entry.kind === "folder").length;
  const totalSizeBytes = children.reduce(
    (sum, row) => sum + (row.entry.kind === "file" ? (row.entry.sizeBytes ?? 0) : 0),
    0,
  );
  return {
    ...match.entry, locationPath, createdAt: null,
    folderStats: match.entry.kind === "folder"
      ? { folderCount, fileCount: children.length - folderCount, totalSizeBytes, partial: false }
      : null,
    addSource: null,
    sourceLink: null,
  };
}
