import { useCallback, useEffect, useRef } from "react";
import type { CollectionEntry } from "../../../components/FileCard";
import type { DriveEntry } from "../../../domain/drive";
import type { LibraryEntity, LibraryEntityRef, LibraryWorkDetail } from "../../../domain/library";
import type { WorkSummary } from "../../../domain/collectionWorks";
import type { LibrarySegment } from "./useLibraryPrefs";
import { avatarListItem, driveEntryToListItem } from "../domain/listItems";
import { wantsCloudPhoto, type ActorPhotoUrls } from "../domain/actorPhoto";

interface Options {
  segment: LibrarySegment;
  segmentItems: LibraryEntity[];
  /** APH: the actor rows currently rendered by the virtualised actor grid. */
  visibleActors: readonly LibraryEntity[];
  /** APH-R1: an actor with an address of its local photo asks for no cloud photo. */
  photoUrls: ActorPhotoUrls;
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
  visibleActors,
  photoUrls,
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
  /** What the wall and the work page showed last: published again when a cloud photo is needed after all (U9). */
  const wallRange = useRef<readonly [number, number] | null>(null);
  const workStills = useRef<{ work: string | null; visible: DriveEntry[] } | null>(null);
  const publishWall = useCallback(
    (start: number, end: number) => {
      wallRange.current = [start, end];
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
      const headerAvatar = entity?.avatarEntryId && wantsCloudPhoto(entity, photoUrls) ? [avatarListItem(entity.avatarEntryId, entity.name)] : [];
      onVisibleEntriesChange([...visible, ...headerAvatar]);
    },
    [entries, summaries, onVisibleEntriesChange, entity, photoUrls],
  );
  const publishVisible = useCallback((start: number, end: number) => {
    modelOnVisible(start, end);
    summaryOnVisible(start, end);
    publishWall(start, end);
  }, [modelOnVisible, publishWall, summaryOnVisible]);

  const onVisibleThumbnails = useCallback((visible: DriveEntry[]) => {
    workStills.current = { work: selectedWork, visible };
    const avatars = (workDetail?.actors ?? []).flatMap((actor) => actor.avatarEntryId && wantsCloudPhoto(actor, photoUrls)
      ? [avatarListItem(actor.avatarEntryId, actor.name)]
      : []);
    onVisibleEntriesChange([...visible.map(driveEntryToListItem), ...avatars]);
  }, [onVisibleEntriesChange, photoUrls, selectedWork, workDetail]);

  const withoutAddress = [...photoUrls].filter(([, url]) => url === null).map(([entityId]) => entityId).join(",");
  useEffect(() => {
    if (!withoutAddress) return;
    if (selectedWork) {
      if (workStills.current?.work === selectedWork) onVisibleThumbnails(workStills.current.visible);
    } else if (entity && wallRange.current) {
      publishWall(...wallRange.current);
    }
  }, [withoutAddress]);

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
      ? visibleActors.flatMap((item) => item.avatarEntryId && wantsCloudPhoto(item, photoUrls) ? [avatarListItem(item.avatarEntryId, item.name)] : [])
      : [];
    if (visibleEntries.length + avatars.length > 0) {
      onVisibleEntriesChange([...visibleEntries, ...avatars]);
    }
  }, [segment, recentKey, summaries, visibleActors, selectedWork, withoutAddress]);

  return {
    publishVisible,
    onVisibleThumbnails,
    coverFor,
  };
}
