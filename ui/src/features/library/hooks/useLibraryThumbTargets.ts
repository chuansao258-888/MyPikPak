import { useCallback, useEffect } from "react";
import type { CollectionEntry } from "../../../components/FileCard";
import type { DriveEntry } from "../../../domain/drive";
import type { LibraryEntity, LibraryEntityRef, LibraryWorkDetail } from "../../../domain/library";
import type { WorkSummary } from "../../../domain/collectionWorks";
import type { LibrarySegment } from "./useLibraryPrefs";
import { avatarListItem, driveEntryToListItem } from "../domain/listItems";

interface Options {
  segment: LibrarySegment;
  segmentItems: LibraryEntity[];
  actorItems: LibraryEntity[];
  entries: DriveEntry[];
  summaries: Record<string, WorkSummary>;
  entity: LibraryEntityRef | null;
  selectedWork: string | null;
  thumbnailUrls: ReadonlyMap<string, string>;
  workDetail: LibraryWorkDetail | null;
  modelOnVisible: (start: number, end: number) => void;
  summaryOnVisible: (start: number, end: number) => void;
  summaryOnVisibleIds: (ids: readonly string[]) => void;
  onVisibleEntriesChange: (entries: readonly CollectionEntry[]) => void;
}

export function useLibraryThumbTargets({
  segment,
  segmentItems,
  actorItems,
  entries,
  summaries,
  entity,
  selectedWork,
  thumbnailUrls,
  workDetail,
  modelOnVisible,
  summaryOnVisible,
  summaryOnVisibleIds,
  onVisibleEntriesChange,
}: Options) {
  const publishVisible = useCallback(
    (start: number, end: number) => {
      modelOnVisible(start, end);
      summaryOnVisible(start, end);
      const visible = entries.slice(start, end + 1).map((entry) => {
        const cover = summaries[entry.id]?.cover;
        if (!cover) {
          return driveEntryToListItem(entry);
        }
        return driveEntryToListItem({
          ...entry,
          id: cover.entryId,
          kind: "file",
          category: cover.source === "videoFrame" ? "video" : "image",
          modifiedAt: cover.modifiedAt,
        });
      });
      const headerAvatar = entity?.avatarEntryId ? [avatarListItem(entity.avatarEntryId, entity.name)] : [];
      onVisibleEntriesChange([...visible, ...headerAvatar]);
    },
    [entries, summaries, summaryOnVisible, onVisibleEntriesChange, entity, modelOnVisible],
  );

  const onVisibleThumbnails = useCallback((visible: DriveEntry[]) => {
    const avatars = (workDetail?.actors ?? []).flatMap((actor) => actor.avatarEntryId
      ? [avatarListItem(actor.avatarEntryId, actor.name)]
      : []);
    onVisibleEntriesChange([...visible.map(driveEntryToListItem), ...avatars]);
  }, [onVisibleEntriesChange, workDetail]);

  const coverFor = (folderId: string) => {
    const cover = summaries[folderId]?.cover;
    return cover ? thumbnailUrls.get(cover.entryId) : thumbnailUrls.get(folderId);
  };

  const recentFolderIds = segment === "series" || segment === "studios"
    ? [...new Set(segmentItems.flatMap((item) => item.recentFolderIds))]
    : [];
  const recentKey = recentFolderIds.join("\u0000");

  useEffect(() => {
    if (recentFolderIds.length > 0) {
      summaryOnVisibleIds(recentFolderIds);
    }
  }, [recentKey]);

  useEffect(() => {
    if (selectedWork) {
      return;
    }
    const visibleEntries = recentFolderIds.flatMap((folderId) => {
      const cover = summaries[folderId]?.cover;
      if (!cover) {
        return [];
      }
      return [driveEntryToListItem({
        id: cover.entryId,
        name: folderId,
        kind: "file" as const,
        category: cover.source === "videoFrame" ? "video" as const : "image" as const,
        sizeBytes: null,
        modifiedAt: cover.modifiedAt,
        starred: false,
      })];
    });
    const avatars = segment === "actors"
      ? actorItems.flatMap((item) => item.avatarEntryId ? [avatarListItem(item.avatarEntryId, item.name)] : [])
      : [];
    if (visibleEntries.length + avatars.length > 0) {
      onVisibleEntriesChange([...visibleEntries, ...avatars]);
    }
  }, [segment, recentKey, summaries, actorItems, selectedWork]);

  return {
    publishVisible,
    onVisibleThumbnails,
    coverFor,
  };
}
