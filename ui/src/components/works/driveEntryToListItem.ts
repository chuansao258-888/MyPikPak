import type { DriveEntry } from "./types";
import type { CollectionEntry } from "../FileCard";
import { formatByteSize } from "../../domain/format";

export function driveEntryToListItem(entry: DriveEntry): CollectionEntry {
  const unknown = "未知";
  return {
    id: entry.id, name: entry.name, kind: entry.kind, category: entry.category,
    sizeLabel: entry.kind === "folder" ? "文件夹" : formatByteSize(entry.sizeBytes, entry.kind, unknown),
    modifiedLabel: entry.modifiedAt ? entry.modifiedAt.slice(0, 10) : unknown,
    modifiedAt: entry.modifiedAt, starred: entry.starred,
  };
}
