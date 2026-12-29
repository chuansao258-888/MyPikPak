import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { BreadcrumbItem } from "../../../components";
import { isShareGoneError } from "../../../domain/portError";
import type { DrivePortError } from "../../files";
import { shareError } from "../components/ShareFeedback";
import type { SessionChanged, SharedFile, SharePort } from "../state/types";

interface CachedLevel {
  items: SharedFile[];
  nextCursor: string | null;
}

const ROOT_KEY = "__share_root__";

function cacheKey(parentId: string | null): string {
  return parentId ?? ROOT_KEY;
}

function mergeFirstPage(cached: CachedLevel | undefined, page: CachedLevel): CachedLevel {
  if (
    cached &&
    cached.items.length >= page.items.length &&
    page.items.length > 0 &&
    page.items.every((item, index) => cached.items[index]?.id === item.id)
  ) {
    return {
      items: [...page.items, ...cached.items.slice(page.items.length)],
      nextCursor: cached.nextCursor,
    };
  }
  return page;
}

export interface UseSharedFolderOptions {
  sessionId: string;
  handle: string | null;
  title: string;
  rootLabel: string;
  initialItems: SharedFile[];
  port: SharePort;
  containerRef?: RefObject<HTMLElement | null>;
  onSessionChanged?: SessionChanged;
  onHandleLost?: () => void;
}

// reuse-ignore: manages external share folder path, cache, pagination and per-level scroll; FilesBreadcrumbs renders path UI
export function useSharedFolder({
  sessionId,
  handle,
  title,
  rootLabel,
  initialItems,
  port,
  containerRef,
  onSessionChanged,
  onHandleLost,
}: UseSharedFolderOptions) {
  const [path, setPath] = useState<BreadcrumbItem[]>([{ id: null, name: title }]);
  const [items, setItems] = useState<SharedFile[]>(initialItems);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<DrivePortError | null>(null);

  const cacheRef = useRef<Map<string, CachedLevel>>(new Map());
  const scrollPositionsRef = useRef<Map<string, number>>(new Map());
  const pendingScrollRef = useRef<number | null>(null);
  const requestSeqRef = useRef(0);
  const levelEpochRef = useRef(0);
  const inFlightRef = useRef(false);
  const currentParentId = path[path.length - 1]?.id ?? null;
  const currentKey = cacheKey(currentParentId);

  useEffect(() => {
    requestSeqRef.current += 1;
    levelEpochRef.current += 1;
    inFlightRef.current = false;
    cacheRef.current = new Map([[ROOT_KEY, { items: initialItems, nextCursor: null }]]);
    scrollPositionsRef.current = new Map();
    pendingScrollRef.current = null;
    setPath([{ id: null, name: title }]);
    setItems(initialItems);
    setNextCursor(null);
    setLoading(false);
    setLoadingMore(false);
    setError(null);
  }, [handle, initialItems, sessionId, title]);

  // LC-116 R8: write the level's scroll position only inside the scroll listener, never while leaving.
  useEffect(() => {
    const scroll = containerRef?.current?.closest<HTMLElement>(".mp-content-scroll") ?? null;
    if (!scroll) return;
    const remember = () => {
      scrollPositionsRef.current.set(currentKey, Math.max(0, scroll.scrollTop));
    };
    scroll.addEventListener("scroll", remember, { passive: true });
    return () => {
      scroll.removeEventListener("scroll", remember);
    };
  }, [containerRef, currentKey]);

  // LC-116 R8: restore the parent's scroll place when going back, or reset to top when opening a folder.
  useLayoutEffect(() => {
    const target = pendingScrollRef.current;
    if (target === null) return;
    const scroll = containerRef?.current?.closest<HTMLElement>(".mp-content-scroll") ?? null;
    if (!scroll) return;
    pendingScrollRef.current = null;
    scroll.scrollTop = target;
  }, [containerRef, currentKey, items]);

  const fetchLevel = useCallback(async (parentId: string | null, cursor: string | null = null) => {
    if (!handle || !port.browse) return;
    if (cursor && inFlightRef.current) return;
    const seq = ++requestSeqRef.current;
    inFlightRef.current = true;
    const key = cacheKey(parentId);
    const cached = cacheRef.current.get(key);
    if (cursor) {
      setLoadingMore(true);
    } else if (!cached) {
      setLoading(true);
    }
    setError(null);
    try {
      const page = await port.browse({ expectedSessionId: sessionId, handle, parentId, cursor });
      if (requestSeqRef.current !== seq) return;
      const merged = cursor
        ? {
            items: [...(cacheRef.current.get(key)?.items ?? []), ...page.items],
            nextCursor: page.nextCursor,
          }
        : mergeFirstPage(cacheRef.current.get(key), page);
      cacheRef.current.set(key, merged);
      setItems(merged.items);
      setNextCursor(merged.nextCursor);
    } catch (failure) {
      if (requestSeqRef.current !== seq) return;
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (isShareGoneError(parsed)) {
        onHandleLost?.();
        return;
      }
      setError(parsed);
    } finally {
      if (requestSeqRef.current === seq) {
        inFlightRef.current = false;
        setLoading(false);
        setLoadingMore(false);
      }
    }
  }, [handle, onHandleLost, onSessionChanged, port, sessionId]);

  const loadAllRemaining = useCallback(async (limit: number): Promise<SharedFile[] | null> => {
    if (!handle || !port.browse) return items;
    const startEpoch = levelEpochRef.current;
    const parentId = currentParentId;
    const key = cacheKey(parentId);
    let currentItems = cacheRef.current.get(key)?.items ?? items;
    let cursor = cacheRef.current.get(key)?.nextCursor ?? nextCursor;
    if (!cursor) return currentItems;
    const seq = ++requestSeqRef.current;
    inFlightRef.current = true;
    setLoadingMore(true);
    setError(null);
    try {
      // One row above the limit is enough to know that the level is too large.
      while (cursor && currentItems.length <= limit) {
        if (levelEpochRef.current !== startEpoch || requestSeqRef.current !== seq) {
          return null;
        }
        const page = await port.browse({ expectedSessionId: sessionId, handle, parentId, cursor });
        if (levelEpochRef.current !== startEpoch || requestSeqRef.current !== seq) {
          return null;
        }
        currentItems = [...currentItems, ...page.items];
        cursor = page.nextCursor;
        cacheRef.current.set(key, { items: currentItems, nextCursor: cursor });
        setItems(currentItems);
        setNextCursor(cursor);
      }
      return currentItems;
    } catch (failure) {
      if (levelEpochRef.current !== startEpoch || requestSeqRef.current !== seq) {
        return null;
      }
      const parsed = shareError(failure, sessionId, onSessionChanged);
      if (isShareGoneError(parsed)) {
        onHandleLost?.();
        return null;
      }
      setError(parsed);
      throw parsed;
    } finally {
      if (requestSeqRef.current === seq) {
        inFlightRef.current = false;
        setLoadingMore(false);
      }
    }
  }, [currentParentId, handle, items, nextCursor, onHandleLost, onSessionChanged, port, sessionId]);

  const enterCachedOrEmpty = useCallback((parentId: string | null) => {
    const cached = cacheRef.current.get(cacheKey(parentId));
    if (cached) {
      setItems(cached.items);
      setNextCursor(cached.nextCursor);
      setLoading(false);
    } else {
      setItems([]);
      setNextCursor(null);
      setLoading(Boolean(handle && port.browse));
    }
  }, [handle, port.browse]);

  const openFolder = useCallback((folderId: string, folderName: string) => {
    levelEpochRef.current += 1;
    pendingScrollRef.current = 0;
    setPath((current) => [...current, { id: folderId, name: folderName }]);
    enterCachedOrEmpty(folderId);
    void fetchLevel(folderId, null);
  }, [enterCachedOrEmpty, fetchLevel]);

  const goUp = useCallback((): boolean => {
    if (path.length <= 1) return false;
    levelEpochRef.current += 1;
    const nextPath = path.slice(0, -1);
    const parentId = nextPath[nextPath.length - 1]?.id ?? null;
    pendingScrollRef.current = scrollPositionsRef.current.get(cacheKey(parentId)) ?? 0;
    setPath(nextPath);
    enterCachedOrEmpty(parentId);
    void fetchLevel(parentId, null);
    return true;
  }, [enterCachedOrEmpty, fetchLevel, path]);

  const navigateTo = useCallback((segment: BreadcrumbItem) => {
    if (segment.id === ROOT_KEY) return;
    const index = path.findIndex((item) => item.id === segment.id);
    if (index < 0 || index === path.length - 1) return;
    levelEpochRef.current += 1;
    const nextPath = path.slice(0, index + 1);
    const parentId = nextPath[nextPath.length - 1]?.id ?? null;
    pendingScrollRef.current = scrollPositionsRef.current.get(cacheKey(parentId)) ?? 0;
    setPath(nextPath);
    enterCachedOrEmpty(parentId);
    void fetchLevel(parentId, null);
  }, [enterCachedOrEmpty, fetchLevel, path]);

  const refresh = useCallback(() => {
    levelEpochRef.current += 1;
    void fetchLevel(currentParentId, null);
  }, [currentParentId, fetchLevel]);

  const loadMore = useCallback(() => {
    if (!nextCursor) return;
    void fetchLevel(currentParentId, nextCursor);
  }, [currentParentId, fetchLevel, nextCursor]);

  const breadcrumbs: BreadcrumbItem[] = [
    { id: ROOT_KEY, name: rootLabel },
    ...path,
  ];
  const currentTitle = path[path.length - 1]?.name ?? title;

  return {
    breadcrumbs,
    currentTitle,
    currentParentId,
    isRoot: path.length <= 1,
    items,
    nextCursor,
    loading,
    loadingMore,
    error,
    openFolder,
    goUp,
    navigateTo,
    refresh,
    loadMore,
    loadAllRemaining,
  };
}
