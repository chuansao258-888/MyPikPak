import { useEffect, useState } from "react";
import type { CollectionsPort, CollectionNode } from "../../../domain/collections";

interface ThumbnailPort {
  requestThumbnailHandles?: (input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[] }) => Promise<{ entryId: string; url: string }[]>;
}

export function useChildCollectionPreviews(port: CollectionsPort, thumbnails: ThumbnailPort, sessionId: string, children: CollectionNode[]) {
  const [previews, setPreviews] = useState<ReadonlyMap<string, readonly string[]>>(new Map());
  const ids = children.map((node) => node.collectionId).join("|");
  useEffect(() => {
    let live = true;
    setPreviews(new Map());
    if (!children.length || !thumbnails.requestThumbnailHandles) return () => { live = false; };
    void Promise.all(children.map(async (node) => ({
      id: node.collectionId,
      items: (await port.listItems({ expectedSessionId: sessionId, collectionId: node.collectionId, includeDescendants: false })).slice(0, 3),
    }))).then(async (groups) => {
      if (!live) return;
      const entries = groups.flatMap((group) => group.items.filter((item) => item.entry?.kind === "file").map((item) => ({ entryId: item.entryId, modifiedAt: item.entry?.modifiedAt })));
      const urls = await thumbnails.requestThumbnailHandles!({ expectedSessionId: sessionId, entries });
      if (!live) return;
      const byEntry = new Map(urls.map((item) => [item.entryId, item.url]));
      setPreviews(new Map(groups.map((group) => [group.id, group.items.map((item) => byEntry.get(item.entryId)).filter((url): url is string => Boolean(url)).slice(0, 3)])));
    }).catch(() => { if (live) setPreviews(new Map()); });
    return () => { live = false; };
  }, [port, thumbnails, sessionId, ids]);
  return previews;
}
