import { useCallback, useEffect, useRef, useState } from "react";
import type { CollectionEntry } from "../../../components";
import type { DrivePort } from "../state/types";

interface UseThumbnailsOptions {
  sessionId: string;
  drivePort: DrivePort;
}

export function useThumbnails({ sessionId, drivePort }: UseThumbnailsOptions) {
  const [thumbnailUrls, setThumbnailUrls] = useState<Map<string, string>>(() => new Map());
  const sessionRef = useRef(sessionId);
  const portRef = useRef(drivePort);
  portRef.current = drivePort;
  const resolvedRef = useRef<Map<string, string>>(new Map());
  const pendingRef = useRef<Set<string>>(new Set());
  const visibleTargetsRef = useRef<Map<string, string | null | undefined>>(new Map());

  useEffect(() => {
    if (sessionRef.current !== sessionId) {
      sessionRef.current = sessionId;
      resolvedRef.current = new Map();
      pendingRef.current = new Set();
      visibleTargetsRef.current = new Map();
      setThumbnailUrls(new Map());
    }
  }, [sessionId]);

  const onVisibleEntriesChange = useCallback(
    (visibleItems: readonly CollectionEntry[]) => {
      const port = portRef.current;
      if (!port.requestThumbnailHandles || !sessionId) return;

      const nextTargets = new Map<string, string | null | undefined>();
      for (const item of visibleItems) {
        if (item.kind === "file") {
          // Only images and videos carry server thumbnails; other types keep the type icon.
          if (item.category === "image" || item.category === "video") {
            nextTargets.set(item.id, item.modifiedAt);
          }
        } else if (item.kind === "folder" && item.previewChildren) {
          for (const child of item.previewChildren.slice(0, 3)) {
            nextTargets.set(child.id, child.modifiedAt);
          }
        }
      }

      const scrolledAway: string[] = [];
      for (const id of visibleTargetsRef.current.keys()) {
        if (!nextTargets.has(id) && pendingRef.current.has(id)) {
          scrolledAway.push(id);
          pendingRef.current.delete(id);
        }
      }
      visibleTargetsRef.current = nextTargets;

      if (scrolledAway.length > 0 && port.cancelThumbnails) {
        void port.cancelThumbnails({ expectedSessionId: sessionId, entryIds: scrolledAway }).catch(() => {});
      }

      const toFetch: { entryId: string; modifiedAt?: string | null }[] = [];
      for (const [entryId, modifiedAt] of nextTargets.entries()) {
        if (!resolvedRef.current.has(entryId) && !pendingRef.current.has(entryId)) {
          pendingRef.current.add(entryId);
          toFetch.push({ entryId, modifiedAt: modifiedAt ?? null });
        }
      }
      if (toFetch.length === 0) return;

      const expectedSession = sessionId;
      void port
        .requestThumbnailHandles({ expectedSessionId: expectedSession, entries: toFetch })
        .then((handles) => {
          if (sessionRef.current !== expectedSession) return;
          let changed = false;
          for (const item of handles) {
            pendingRef.current.delete(item.entryId);
            if (item.url && resolvedRef.current.get(item.entryId) !== item.url) {
              resolvedRef.current.set(item.entryId, item.url);
              changed = true;
            }
          }
          for (const req of toFetch) {
            pendingRef.current.delete(req.entryId);
          }
          if (changed) {
            setThumbnailUrls(new Map(resolvedRef.current));
          }
        })
        .catch(() => {
          for (const req of toFetch) {
            pendingRef.current.delete(req.entryId);
          }
        });
    },
    [sessionId],
  );

  return { thumbnailUrls, onVisibleEntriesChange };
}
