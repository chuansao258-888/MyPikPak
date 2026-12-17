import { useEffect, useRef, useState } from "react";
import type { DriveEntry } from "../../../domain/drive";
import type { WorkSummary } from "../../../domain/collectionWorks";
import type { DrivePort } from "../../files";

const MAX_DEPTH = 3;
const MAX_SUBFOLDERS_PER_LEVEL = 4;
const COVER_HINT = /(poster|cover|folder|front|fanart|backdrop|\u5c01\u9762|\u6d77\u62a5)/i;

function pickBestCover(entries: readonly DriveEntry[]): DriveEntry | null {
  const images = entries.filter((e) => e.kind === "file" && e.category === "image");
  if (images.length > 0) {
    return images.find((e) => COVER_HINT.test(e.name)) ?? images[0]!;
  }
  const videos = entries.filter((e) => e.kind === "file" && e.category === "video");
  return videos[0] ?? null;
}

export async function resolveFolderCoverRecursive(
  listDirectory: NonNullable<DrivePort["listDirectory"]>,
  sessionId: string,
  rootFolderId: string,
  isCancelled: () => boolean,
): Promise<DriveEntry | null> {
  const visited = new Set<string>([rootFolderId]);
  let frontier: string[] = [rootFolderId];
  for (let depth = 0; depth < MAX_DEPTH && frontier.length > 0 && !isCancelled(); depth++) {
    const nextFrontier: string[] = [];
    for (const parentId of frontier) {
      if (isCancelled()) return null;
      let items: DriveEntry[] = [];
      try {
        const local = await listDirectory({ parentId, expectedSessionId: sessionId, localOnly: true });
        items = local.items;
      } catch {
        items = [];
      }
      if (items.length === 0 && !isCancelled()) {
        try {
          const remote = await listDirectory({ parentId, expectedSessionId: sessionId, localOnly: false });
          items = remote.items;
        } catch {
          items = [];
        }
      }
      const cover = pickBestCover(items);
      if (cover) return cover;
      const subfolders = items.filter((e) => e.kind === "folder").slice(0, MAX_SUBFOLDERS_PER_LEVEL);
      for (const folder of subfolders) {
        if (visited.add(folder.id)) nextFrontier.push(folder.id);
      }
    }
    frontier = nextFrontier.slice(0, MAX_SUBFOLDERS_PER_LEVEL);
  }
  return null;
}

/**
 * Fallback recursive cover resolver for collection folders whose children have
 * not yet been indexed in local `search_index_entries`. Populates local cache
 * via `listDirectory` so subsequent opens resolve synchronously in SQLite.
 */
export function useRecursiveFolderCovers(
  listDirectory: DrivePort["listDirectory"] | undefined,
  sessionId: string,
  entries: readonly DriveEntry[],
  summaries: Record<string, WorkSummary>,
  onCoverFound?: (entry: DriveEntry) => void,
): ReadonlyMap<string, DriveEntry> {
  const [resolved, setResolved] = useState<Map<string, DriveEntry>>(() => new Map());
  const probedRef = useRef<Set<string>>(new Set());
  const sessionRef = useRef(sessionId);
  const onFoundRef = useRef(onCoverFound);
  onFoundRef.current = onCoverFound;

  if (sessionRef.current !== sessionId) {
    sessionRef.current = sessionId;
    probedRef.current = new Set();
  }

  useEffect(() => {
    setResolved(new Map());
  }, [sessionId]);

  useEffect(() => {
    if (!listDirectory) return;
    const targets = entries.filter((entry) => {
      if (entry.kind !== "folder") return false;
      const summary = summaries[entry.id];
      if (!summary || summary.cover) return false;
      return !probedRef.current.has(entry.id);
    });
    if (targets.length === 0) return;

    let cancelled = false;
    for (const target of targets) probedRef.current.add(target.id);

    const run = async () => {
      for (const target of targets) {
        if (cancelled) return;
        const cover = await resolveFolderCoverRecursive(listDirectory, sessionId, target.id, () => cancelled);
        if (cancelled || !cover) continue;
        setResolved((prev) => {
          const next = new Map(prev);
          next.set(target.id, cover);
          return next;
        });
        onFoundRef.current?.(cover);
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, [listDirectory, sessionId, entries, summaries]);

  return resolved;
}
