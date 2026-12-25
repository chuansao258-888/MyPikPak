import { useEffect, useState } from "react";
import type { CollectionNode, CollectionsPort } from "../../../domain/collections";
import type { CollectionWorksPort, WorkSummary } from "../../../domain/collectionWorks";
import type { DrivePort } from "../../files";
import { toCollectionEntry } from "../collectionItems";
import { resolveFolderCoverRecursive } from "./useRecursiveFolderCovers";

export type CinemaShelf = { count: number; posters: ReturnType<typeof toCollectionEntry>[]; workIds?: readonly string[] };

export const NO_SHELVES: ReadonlyMap<string, CinemaShelf> = new Map();

/** null until the shelves were read once: a number of works before that would be made up (U5). */
export function useCinemaOverview(
  port: CollectionsPort,
  works: CollectionWorksPort | undefined,
  sessionId: string,
  roots: CollectionNode[],
  enabled: boolean,
  listDirectory?: DrivePort["listDirectory"],
) {
  const [shelves, setShelves] = useState<ReadonlyMap<string, CinemaShelf> | null>(null);
  useEffect(() => {
    if (!enabled || !works) return;
    if (roots.length === 0) { setShelves(null); return; }
    let live = true;
    void Promise.all(roots.map(async ({ collectionId }) => {
      const items = await port.listItems({ expectedSessionId: sessionId, collectionId, includeDescendants: true });
      const folders = items.filter((item) => item.entry?.kind === "folder").sort((a, b) => b.addedAtMs - a.addedAtMs);
      const summaries = new Map<string, WorkSummary>();
      const covers = new Map<string, WorkSummary>();
      for (let start = 0; live && start < folders.length; start += 500) {
        const rows = await works.workSummaries({ expectedSessionId: sessionId, folderIds: folders.slice(start, start + 500).map((item) => item.entryId) });
        for (const row of rows) {
          if (row.isWork) summaries.set(row.folderId, row);
          if (row.cover) covers.set(row.folderId, row);
        }
      }
      const posters = folders.filter((item) => covers.has(item.entryId)).slice(0, 3).flatMap((item) => {
        const cover = covers.get(item.entryId)?.cover;
        return cover && item.entry ? [toCollectionEntry({ ...item.entry, id: cover.entryId, kind: "file", category: cover.source === "videoFrame" ? "video" : "image", modifiedAt: cover.modifiedAt })] : [];
      });
      if (posters.length < 3) {
        for (const item of items) {
          if (posters.length >= 3) break;
          if (item.entry && item.entry.kind === "file" && (item.entry.category === "image" || item.entry.category === "video")) {
            posters.push(toCollectionEntry(item.entry));
          }
        }
      }
      if (posters.length < 3 && listDirectory) {
        const uncovered = folders.filter((item) => !covers.has(item.entryId)).slice(0, 3 - posters.length);
        for (const item of uncovered) {
          if (!live || posters.length >= 3) break;
          const found = await resolveFolderCoverRecursive(listDirectory, sessionId, item.entryId, () => !live);
          if (found) posters.push(toCollectionEntry(found));
        }
      }
      return [collectionId, { count: summaries.size, posters, workIds: [...summaries.keys()] }] as const;
    })).then((rows) => { if (live) setShelves(new Map(rows)); }).catch(() => {});
    return () => { live = false; };
  }, [port, works, sessionId, roots, enabled, listDirectory]);
  return shelves;
}
