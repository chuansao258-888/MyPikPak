import type { DriveEntry } from "./types";
import type { CollectionEntry } from "../FileCard";
import { formatByteSize } from "../../domain/format";

export function driveEntryToListItem(entry: DriveEntry, labels: { unknown: string; folder: string }): CollectionEntry {
  const { unknown, folder } = labels;
  return {
    id: entry.id, name: entry.name, kind: entry.kind, category: entry.category,
    sizeLabel: entry.kind === "folder" ? folder : formatByteSize(entry.sizeBytes, entry.kind, unknown),
    modifiedLabel: entry.modifiedAt ? entry.modifiedAt.slice(0, 10) : unknown,
    modifiedAt: entry.modifiedAt, starred: entry.starred,
  };
}
