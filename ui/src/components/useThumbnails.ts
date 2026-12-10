import { useCallback, useEffect, useMemo, useRef, useSyncExternalStore } from "react";
import type { CollectionEntry, CollectionPreviewChild } from "./FileCard";
import { thumbnailUrlCache } from "./thumbnailUrlCache";

/** THC-B18: leading-edge + trailing throttle so handle requests keep firing mid-scroll. */
const THUMBNAIL_SCROLL_THROTTLE_MS = 250;

/**
 * THC-B11: shared by Files/Recent/Starred/search/collections. Deliberately
 * feature-neutral so every consumer reads the same session-scoped LRU.
 */
export interface ThumbnailPort {
  folderPreviews?(input: { expectedSessionId: string; folderIds: string[] }): Promise<Record<string, CollectionPreviewChild[]>>;
  requestThumbnailHandles?(input: {
    expectedSessionId: string;
    entries: { entryId: string; modifiedAt?: string | null; retry?: boolean }[];
  }): Promise<{ entryId: string; url: string }[]>;
  cancelThumbnails?(input: { expectedSessionId: string; entryIds: string[] }): Promise<void>;
}

interface UseThumbnailsOptions {
  sessionId: string;
  drivePort: ThumbnailPort;
  scope?: number | string;
}

interface ThumbnailState {
  key: string;
  session: string;
  generation: number;
  pending: Map<string, number>;
  targets: Map<string, string | null | undefined>;
  queried: Set<string>;
  visible: readonly CollectionEntry[];
  timer: ReturnType<typeof setTimeout> | undefined;
  lastSendAt: number;
  sent: boolean;
  request: number;
  retried: Set<string>;
  /** THC-S14 (PR-3a): ids waiting to join the next throttled send with retry:true. */
  retry: Set<string>;
  /** In-flight cancelThumbnails promises the retry batch must serialize behind. */
  cancelBarriers: Map<string, Promise<void>>;
}

const freshState = (): ThumbnailState => ({
  key: "",
  session: "",
  generation: 0,
  pending: new Map(),
  targets: new Map(),
  queried: new Set(),
  visible: [],
  timer: undefined,
  lastSendAt: 0,
  sent: false,
  request: 0,
  retried: new Set(),
  retry: new Set(),
  cancelBarriers: new Map(),
});

const normalized = (modifiedAt: string | null | undefined) => modifiedAt ?? null;

export function useThumbnails({ sessionId, drivePort, scope = 0 }: UseThumbnailsOptions) {
  thumbnailUrlCache.useSession(sessionId);
  const version = useSyncExternalStore(
    thumbnailUrlCache.subscribe,
    thumbnailUrlCache.getVersion,
    thumbnailUrlCache.getVersion,
  );
  const thumbnailUrls = useMemo(
    () => thumbnailUrlCache.urlsSnapshot(sessionId),
    [sessionId, version],
  );
  const folderPreviews = useMemo(
    () => thumbnailUrlCache.previewsSnapshot(sessionId),
    [sessionId, version],
  );
  const state = useRef<ThumbnailState>(freshState());
  const portRef = useRef<ThumbnailPort>(drivePort);
  portRef.current = drivePort;
  const key = `${sessionId}:${scope}`;
  const keyRef = useRef(key);
  keyRef.current = key;
  const rerunRef = useRef<(visible: readonly CollectionEntry[]) => void>(() => {});
  const sessionRef = useRef(sessionId);
  sessionRef.current = sessionId;

  const dispatch = useCallback(
    (entries: { entryId: string; modifiedAt: string | null; retry?: boolean }[]) => {
      const s = state.current;
      const port = portRef.current;
      if (!entries.length || !port.requestThumbnailHandles) return;
      const session = sessionRef.current;
      const generation = s.generation;
      const request = ++s.request;
      const requested = new Map(entries.map((entry) => [entry.entryId, entry.modifiedAt]));
      for (const entry of entries) s.pending.set(entry.entryId, request);
      const settle = () => {
        for (const entry of entries) {
          if (s.pending.get(entry.entryId) === request) s.pending.delete(entry.entryId);
        }
      };
      void port
        .requestThumbnailHandles({ expectedSessionId: session, entries })
        .then((handles) => {
          const current = s.generation === generation && s.session === session && sessionRef.current === session;
          if (current) {
            const writes: { id: string; modifiedAt: string | null; url: string }[] = [];
            for (const handle of handles) {
              if (s.pending.get(handle.entryId) !== request || !handle.url) continue;
              if (!s.targets.has(handle.entryId)) continue;
              const modifiedAt = requested.get(handle.entryId);
              if (modifiedAt === undefined || normalized(s.targets.get(handle.entryId)) !== modifiedAt) continue;
              writes.push({ id: handle.entryId, modifiedAt, url: handle.url });
            }
            thumbnailUrlCache.setUrls(session, writes);
          }
          settle();
        })
        .catch(settle);
    },
    [],
  );

  /**
   * THC-S14 (PR-3a): entries that must leave on the next send — uncached
   * targets, plus the ids the renderer reported via img.onerror, which join
   * this THC-B18 throttled send with `retry: true` instead of issuing their
   * own request.
   */
  const pendingEntries = useCallback(() => {
    const s = state.current;
    const session = sessionRef.current;
    const entries = [...s.targets]
      .filter(
        ([id, modifiedAt]) =>
          !thumbnailUrlCache.hasUrl(session, id, modifiedAt) && !s.pending.has(id),
      )
      .map(([entryId, modifiedAt]) => ({
        entryId,
        modifiedAt: normalized(modifiedAt),
        ...(s.retry.has(entryId) ? { retry: true } : {}),
      }));
    for (const id of s.retry) {
      if (entries.some((entry) => entry.entryId === id)) continue;
      if (!s.targets.has(id)) {
        s.retry.delete(id);
        continue;
      }
      // Still cached (a racing re-request filled it): no retry needed.
      if (thumbnailUrlCache.hasUrl(session, id, s.targets.get(id)) || s.pending.has(id)) {
        s.retry.delete(id);
        continue;
      }
      entries.push({ entryId: id, modifiedAt: normalized(s.targets.get(id)), retry: true });
    }
    return entries;
  }, []);

  const sendNow = useCallback(() => {
    const s = state.current;
    if (s.timer) {
      clearTimeout(s.timer);
      s.timer = undefined;
    }
    const entries = pendingEntries();
    if (!entries.length) return;
    s.sent = true;
    s.lastSendAt = Date.now();
    for (const entry of entries) s.retry.delete(entry.entryId);
    // Serialize the batch behind any in-flight cancelThumbnails of retried
    // ids (async Tauri IPC could otherwise cancel the freshly (re-)issued
    // retry handle).
    const barriers = entries
      .map((entry) => s.cancelBarriers.get(entry.entryId))
      .filter((barrier): barrier is Promise<void> => barrier !== undefined);
    for (const entry of entries) s.cancelBarriers.delete(entry.entryId);
    const run = () => {
      const current = state.current;
      const live = entries
        .filter((entry) => current.session === sessionRef.current && current.targets.has(entry.entryId))
        .map((entry) => ({ ...entry, modifiedAt: normalized(current.targets.get(entry.entryId)) }));
      if (live.length) dispatch(live);
    };
    if (barriers.length) void Promise.all(barriers).then(run, run);
    else run();
  }, [dispatch, pendingEntries]);

  /** THC-B18 leading-edge + trailing throttle applied to the merged batch. */
  const pump = useCallback(() => {
    const s = state.current;
    if (!pendingEntries().length) return;
    const elapsed = Date.now() - s.lastSendAt;
    if (!s.sent || elapsed >= THUMBNAIL_SCROLL_THROTTLE_MS) sendNow();
    else if (!s.timer) s.timer = setTimeout(sendNow, THUMBNAIL_SCROLL_THROTTLE_MS - elapsed);
  }, [pendingEntries, sendNow]);

  const onVisibleEntriesChange = useCallback((visibleItems: readonly CollectionEntry[]) => {
    const s = state.current;
    const session = sessionRef.current;
    const currentKey = keyRef.current;
    if (s.session !== session) {
      if (s.timer) clearTimeout(s.timer);
      s.timer = undefined;
      if (s.session && s.pending.size) {
        void portRef.current
          .cancelThumbnails?.({ expectedSessionId: s.session, entryIds: [...s.pending.keys()] })
          .catch(() => {});
      }
      s.session = session;
      s.generation++;
      s.pending.clear();
      s.targets.clear();
      s.queried.clear();
      s.retried.clear();
      s.retry.clear();
      s.cancelBarriers.clear();
      s.sent = false;
      s.lastSendAt = 0;
    }
    if (s.key !== currentKey) {
      // THC-B11: the URL cache survives a folder/page switch; reset per-view
      // bookkeeping (including any stale in-flight pending ids) so returning to
      // a kept-alive view always dispatches missing thumbnails immediately.
      if (s.timer) clearTimeout(s.timer);
      s.timer = undefined;
      s.key = currentKey;
      s.sent = false;
      s.lastSendAt = 0;
      s.pending.clear();
      s.retried.clear();
      s.retry.clear();
      s.cancelBarriers.clear();
      s.queried.clear();
    }
    s.visible = visibleItems;
    const port = portRef.current;
    if (!session) return;

    const missing = visibleItems
      .filter(
        (item) =>
          item.kind === "folder" &&
          !item.previewChildren &&
          !thumbnailUrlCache.hasPreview(session, item.id, item.modifiedAt) &&
          !s.queried.has(item.id),
      )
      .map((item) => item.id);
    if (port.folderPreviews && missing.length) {
      const generation = s.generation;
      for (const id of missing) s.queried.add(id);
      for (let i = 0; i < missing.length; i += 100) {
        const ids = missing.slice(i, i + 100);
        void port
          .folderPreviews({ expectedSessionId: session, folderIds: ids })
          .then((result) => {
            if (s.generation !== generation || s.session !== session) return;
            thumbnailUrlCache.setPreviews(
              session,
              ids.map((id) => {
                const folder = visibleItems.find((item) => item.id === id);
                return { id, modifiedAt: folder?.modifiedAt ?? null, children: result[id] ?? [] };
              }),
            );
            rerunRef.current(s.visible);
          })
          .catch(() => {
            for (const id of ids) s.queried.delete(id);
          });
      }
    }

    const targets = new Map<string, string | null | undefined>();
    for (const item of visibleItems) {
      if (item.kind === "file" && (item.category === "image" || item.category === "video")) {
        targets.set(item.id, item.modifiedAt);
      }
      if (item.kind === "folder") {
        const previews =
          item.previewChildren ??
          thumbnailUrlCache.getPreview(session, item.id, item.modifiedAt) ??
          [];
        for (const child of previews.slice(0, 3)) targets.set(child.id, child.modifiedAt);
      }
    }

    const away: string[] = [];
    for (const id of s.pending.keys()) {
      if (!targets.has(id)) {
        if (!thumbnailUrlCache.hasUrl(session, id, s.targets.get(id))) {
          away.push(id);
        }
        s.pending.delete(id);
      }
    }
    for (const id of s.retried) {
      if (!targets.has(id)) {
        s.retried.delete(id);
        s.retry.delete(id);
      }
    }
    s.targets = targets;
    if (away.length) {
      void port.cancelThumbnails?.({ expectedSessionId: session, entryIds: away }).catch(() => {});
    }

    // THC-B18: leading-edge + trailing throttle (a pump, not a trailing
    // debounce). A continuous scroll keeps issuing requests mid-gesture;
    // THC-S14 (PR-3a) merged img.onerror retries leave through here too.
    pump();
  }, [dispatch, pump]);

  rerunRef.current = onVisibleEntriesChange;

  /**
   * THC-B11 (5): a stale/evicted handle 404s the image. Drop the cached URL so
   * the card falls back to its icon, then re-request exactly once.
   * THC-S14 (PR-3a): the retry does NOT issue its own request — the id joins
   * the next THC-B18 throttled send with `retry: true`, so an error storm is
   * one batched IPC, and the host reports the direct link it issued as dead.
   * The diag line carries the entry id only — never the URL (THC-B08).
   */
  const onThumbnailError = useCallback(
    (entryId: string, _url: string) => {
      const s = state.current;
      const session = sessionRef.current;
      if (!session) return;
      if (typeof window !== "undefined") {
        window.dispatchEvent(
          new CustomEvent("mypikpak:diag", {
            detail: {
              level: "warn",
              source: "thumb",
              message: `img_error entry=${entryId} retried=${s.retried.has(entryId)} in_targets=${s.targets.has(entryId)}`,
            },
          }),
        );
      }
      thumbnailUrlCache.dropUrl(session, entryId);
      if (s.retried.has(entryId) || !s.targets.has(entryId)) return;
      s.retried.add(entryId);
      s.pending.delete(entryId);
      s.retry.add(entryId);
      // Hand the cancel to the batch as a barrier: the coalesced send must
      // still land AFTER this cancelThumbnails (async Tauri IPC would
      // otherwise be able to cancel the freshly issued retry handle).
      const cancel = portRef.current.cancelThumbnails?.({ expectedSessionId: session, entryIds: [entryId] });
      if (cancel) s.cancelBarriers.set(entryId, cancel.catch(() => {}));
      pump();
    },
    [pump],
  );

  useEffect(
    () => () => {
      if (state.current.timer) clearTimeout(state.current.timer);
    },
    [],
  );

  return { thumbnailUrls, folderPreviews, onVisibleEntriesChange, onThumbnailError };
}