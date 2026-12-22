import type { DriveEntry } from "../../../domain/drive";
import type { CollectionEntry } from "../../../components/FileCard";
import { driveEntryToListItem as driveEntryToListItemBase } from "../../../components/works/driveEntryToListItem";
import { zhCN } from "../../../locales/zh-CN";

const DRIVE_ITEM_LABELS = { unknown: zhCN.unknownMeta, folder: zhCN.folderKindLabel } as const;

export function driveEntryToListItem(entry: DriveEntry): CollectionEntry {
  return driveEntryToListItemBase(entry, DRIVE_ITEM_LABELS);
}

/** One builder for the entity avatar list item shared by the wall header, the
 *  actor grid and the work page targets. */
export function avatarListItem(avatarEntryId: string, name: string): CollectionEntry {
  return driveEntryToListItem({
    id: avatarEntryId,
    name,
    kind: "file",
    category: "image",
    sizeBytes: null,
    modifiedAt: null,
    starred: false,
  });
}
