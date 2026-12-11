import { useCallback, useEffect, useMemo, useRef, useSyncExternalStore } from "react";
import type { CollectionEntry, CollectionPreviewChild } from "./FileCard";
import { canonicalModifiedAt, thumbnailUrlCache } from "./thumbnailUrlCache";
import { FirstScreenMeter } from "./firstScreenMeter";

/** THC-B18: leading-edge + trailing throttle so handle requests keep firing mid-scroll. */
const THUMBNAIL_SCROLL_THROTTLE_MS = 250;

/** THC-S16b: upgrade ask delays after the handle issue time; at most one ask per step. THC-S17: denser steps so the first screen upgrades. */
const THUMBNAIL_UPGRADE_SCHEDULE_MS = [400, 700, 1000, 1500, 3000];
/** THC-S16: the single per-hook timer interval that checks pending handle issues.
 * THC-S17: 100 ms so no schedule step fires later than ~100 ms after its deadline. */
const THUMBNAIL_UPGRADE_TICK_MS = 100;
/** THC-S16 (PR-5): the host caps one handles request (HANDLES_MAX_ENTRIES);
 * upgrade entries only fill the room left under this cap. */
const THUMBNAIL_HANDLES_CAP = 500;
/** THC-S18 (a): a direct tile that errors re-loads the SAME URL once after this
 * delay before the error counts as a failure (transient CDN burst failures). */
const THUMBNAIL_SOFT_RETRY_MS = 300;
/** THC-S18 (a): true for our own handle URL, in either scheme form (`mypikpak-thumb://` or the Tauri host form). */
const isHandleUrl = (url: string) => url.includes("mypikpak-thumb");

/**
 * THC-B11: shared by Files/Recent/Starred/search/collections. Deliberately
 * feature-neutral so every consumer reads the same session-scoped LRU.
 */
export interface ThumbnailPort {
  folderPreviews?(input: { expectedSessionId: string; folderIds: string[] }): Promise<Record<string, CollectionPreviewChild[]>>;
  requestThumbnailHandles?(input: {
    expectedSessionId: string;
    entries: { entryId: string; modifiedAt?: string | null; retry?: boolean; upgrade?: boolean }[];
  }): Promise<{ entryId: string; url: string }[]>;
  cancelThumbnails?(input: { expectedSessionId: string; entryIds: string[] }): Promise<void>;
}

interface UseThumbnailsOptions {
  sessionId: string;
  drivePort: ThumbnailPort;
  scope?: number | string;
  /**
   * THC-S16 (PR-2): opt-in late upgrade to direct. Enable only where the
   * consumer wires the img `onLoad` to the returned `onThumbnailLoad`
   * (files grid/list, search results, collections list). Default false.
   */
  upgrade?: boolean;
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
  /** THC-S16: ids whose tile fired onLoad in this view. */
  loaded: Set<string>;
  /** THC-S16b: handle-issuing answer time per id, kept until the schedule ends. */
  issued: Map<string, number>;
  /** THC-S16b: answered upgrade asks per id (0-based next step in the schedule). */
  attempts: Map<string, number>;
  /** THC-S16 (PR-5): ids waiting to join the next throttled send with upgrade:true. */
  upgrade: Set<string>;
  /** THC-S16: per-request upgrade ids whose answer has not arrived yet. */
  upgradeSent: Map<number, Set<string>>;
  /** THC-S16: the single per-hook upgrade-check timer, while anything pends. */
  upgradeTimer: ReturnType<typeof setTimeout> | undefined;
  /**
   * THC-S18 (a): the URL a direct tile already got one soft retry for, per id.
   * A second error of the SAME url is a real failure (the THC-B11 retry path).
   */
  softTried: Map<string, string>;
  /** THC-S18 (a): pending soft-retry timers, per id. */
  softTimers: Map<string, ReturnType<typeof setTimeout>>;
  /** THC-S16 (PR-2): opt-in flag for the whole upgrade machinery. */
  upgradeEnabled: boolean;
}

/** THC-S18 (a): forget every outstanding soft retry (view/session reset, unmount). */
function clearSoftRetries(s: ThumbnailState) {
  for (const timer of s.softTimers.values()) clearTimeout(timer);
  s.softTimers.clear();
  s.softTried.clear();
}

/** THC-S18 (a): drop one id's soft-retry record and its pending timer. */
function forgetSoftRetry(s: ThumbnailState, entryId: string) {
  const timer = s.softTimers.get(entryId);
  if (timer !== undefined) clearTimeout(timer);
  s.softTimers.delete(entryId);
  s.softTried.delete(entryId);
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
  loaded: new Set(),
  issued: new Map(),
  attempts: new Map(),
  upgrade: new Set(),
  upgradeSent: new Map(),
  upgradeTimer: undefined,
  softTried: new Map(),
  softTimers: new Map(),
  upgradeEnabled: false,
});

/** THC-S16d: targets, the requested map, the answer check and the handles DTO
 * all carry the canonical epoch-milliseconds form. */
const normalized = (modifiedAt: string | null | undefined) => canonicalModifiedAt(modifiedAt);

/** THC-B08: UI diag lines ride the shared window event; ids/URLs only when the rule says so. */
const emitDiag = (level: "info" | "warn", message: string) => {
  if (typeof window === "undefined") return;
  window.dispatchEvent(
    new CustomEvent("mypikpak:diag", { detail: { level, source: "thumb", message } }),
  );
};

/** THC-S16b: true while an upgrade ask for this id has an answer outstanding. */
const upgradeInFlight = (s: ThumbnailState, entryId: string) => {
  for (const ids of s.upgradeSent.values()) {
    if (ids.has(entryId)) return true;
  }
  return false;
};

export function useThumbnails({ sessionId, drivePort, scope = 0, upgrade = false }: UseThumbnailsOptions) {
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
  state.current.upgradeEnabled = upgrade;
  /** THC-S16c: per-instance first-screen meter; only fed while upgrade is opted in. */
  const meterRef = useRef<FirstScreenMeter | undefined>(undefined);
  if (!meterRef.current) meterRef.current = new FirstScreenMeter((line) => emitDiag("info", line));
  const portRef = useRef<ThumbnailPort>(drivePort);
  portRef.current = drivePort;
  const key = `${sessionId}:${scope}`;
  const keyRef = useRef(key);
  keyRef.current = key;
  const rerunRef = useRef<(visible: readonly CollectionEntry[]) => void>(() => {});
  const sessionRef = useRef(sessionId);
  sessionRef.current = sessionId;

  const dispatch = useCallback(
    (
      entries: { entryId: string; modifiedAt: string | null; retry?: boolean; upgrade?: boolean }[],
      upgradeIds: Set<string>,
    ) => {
      const s = state.current;
      const port = portRef.current;
      if (!entries.length || !port.requestThumbnailHandles) return;
      const session = sessionRef.current;
      const generation = s.generation;
      const request = ++s.request;
      if (upgradeIds.size) s.upgradeSent.set(request, upgradeIds);
      const requested = new Map(entries.map((entry) => [entry.entryId, entry.modifiedAt]));
      for (const entry of entries) s.pending.set(entry.entryId, request);
      const settle = () => {
        for (const entry of entries) {
          if (s.pending.get(entry.entryId) === request) s.pending.delete(entry.entryId);
        }
        s.upgradeSent.delete(request);
      };
      void port
        .requestThumbnailHandles({ expectedSessionId: session, entries })
        .then((handles) => {
          const current = s.generation === generation && s.session === session && sessionRef.current === session;
          const pendingUpgrades = s.upgradeSent.get(request);
          s.upgradeSent.delete(request);
          if (current) {
            const writes: { id: string; modifiedAt: string | null; url: string }[] = [];
            const answered = new Map<string, string>();
            for (const handle of handles) {
              if (s.pending.get(handle.entryId) !== request || !handle.url) continue;
              if (!s.targets.has(handle.entryId)) continue;
              const modifiedAt = requested.get(handle.entryId);
              if (modifiedAt === undefined || normalized(s.targets.get(handle.entryId)) !== modifiedAt) continue;
              answered.set(handle.entryId, handle.url);
            }
            for (const [entryId, url] of answered) {
              if (pendingUpgrades?.has(entryId)) continue; // swapped below, with the load gate
              // THC-S16: only a handle (our protocol) answer needs the upgrade
              // watch; a Direct answer is already the CDN URL. THC-S16b: an
              // already-tracked issue time is never overwritten by a later
              // answer for the same handle.
              if (s.upgradeEnabled && url.includes("mypikpak-thumb") && !s.issued.has(entryId)) {
                s.issued.set(entryId, Date.now());
              }
              writes.push({ id: entryId, modifiedAt: requested.get(entryId) ?? null, url });
            }
            if (pendingUpgrades?.size) {
              // THC-S16b: each answer counts one attempt. A Direct URL ends
              // the schedule; a non-Direct answer keeps the issue time so the
              // next schedule step applies; after the last step the entry is forgotten.
              for (const entryId of pendingUpgrades) {
                s.upgrade.delete(entryId);
                const url = answered.get(entryId);
                const direct = url !== undefined && !url.includes("mypikpak-thumb");
                const attempts = (s.attempts.get(entryId) ?? 0) + 1;
                if (direct || attempts >= THUMBNAIL_UPGRADE_SCHEDULE_MS.length || !s.issued.has(entryId)) {
                  s.attempts.delete(entryId);
                  s.issued.delete(entryId);
                } else {
                  s.attempts.set(entryId, attempts);
                }
                // PR-1: swap only if the tile has still not fired onLoad;
                // PR-4: NO cancelThumbnails — the Rust fetch finishes into
                // the disk cache.
                if (url && !s.loaded.has(entryId)) {
                  writes.push({ id: entryId, modifiedAt: requested.get(entryId) ?? null, url });
                }
              }
            }
            thumbnailUrlCache.setUrls(session, writes);
            // THC-S16c: stamp the moment each tile's current URL was set.
            if (s.upgradeEnabled) {
              const setAt = performance.now();
              for (const write of writes) meterRef.current?.noteUrlSet(write.id, setAt);
            }
            scheduleUpgradeTick();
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
  const pendingEntries = useCallback((): {
    entryId: string;
    modifiedAt: string | null;
    retry?: boolean;
    upgrade?: boolean;
  }[] => {
    const s = state.current;
    const session = sessionRef.current;
    const entries: {
      entryId: string;
      modifiedAt: string | null;
      retry?: boolean;
      upgrade?: boolean;
    }[] = [...s.targets]
      .filter(
        ([id, modifiedAt]) =>
          !thumbnailUrlCache.hasUrl(session, id, modifiedAt) &&
          !s.pending.has(id) &&
          // THC-B11(5): a tile whose one retry already failed stays on its
          // icon for this view; the 100 ms upgrade tick must not re-send it.
          !(s.retried.has(id) && !s.retry.has(id)),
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
    // THC-S16 (PR-5): upgrade ids are appended explicitly — they bypass the
    // hasUrl / "still cached" filter (their handle URL IS cached) — go LAST,
    // and only fill the room left under the host's 500-entry cap; the rest
    // stay pending in s.upgrade for the next send.
    if (s.upgradeEnabled && s.upgrade.size) {
      const sending = new Set(entries.map((entry) => entry.entryId));
      let room = THUMBNAIL_HANDLES_CAP - entries.length;
      for (const id of s.upgrade) {
        if (room <= 0) break;
        if (!s.targets.has(id) || s.loaded.has(id)) {
          s.upgrade.delete(id);
          continue;
        }
        // A normal/retry send for this id wins; the upgrade re-arms from the
        // next handle issue.
        if (sending.has(id) || s.retry.has(id)) {
          s.upgrade.delete(id);
          continue;
        }
        // Another request is still in flight for it: wait for its answer.
        if (s.pending.has(id)) continue;
        entries.push({ entryId: id, modifiedAt: normalized(s.targets.get(id)), upgrade: true });
        room -= 1;
      }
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
    // THC-S16: ids actually leaving with upgrade:true leave the queue here;
    // their attempt is counted when the answer arrives (THC-S16b).
    const upgradeIds = new Set(entries.filter((entry) => entry.upgrade).map((entry) => entry.entryId));
    for (const id of upgradeIds) s.upgrade.delete(id);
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
      if (!live.length) return;
      const liveUpgrades = new Set(
        live.filter((entry) => entry.upgrade).map((entry) => entry.entryId),
      );
      dispatch(live, liveUpgrades);
      scheduleUpgradeTick();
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

  /**
   * THC-S16: ONE 100 ms timer per hook instance (not per tile) runs while any
   * handle issue or queued upgrade is pending.
   */
  const upgradeTickRef = useRef<() => void>(() => {});
  const scheduleUpgradeTick = useCallback(() => {
    const s = state.current;
    if (!s.upgradeEnabled) return;
    if (!s.issued.size && !s.upgrade.size) return;
    if (s.upgradeTimer !== undefined) return;
    s.upgradeTimer = setTimeout(() => {
      const current = state.current;
      current.upgradeTimer = undefined;
      upgradeTickRef.current();
    }, THUMBNAIL_UPGRADE_TICK_MS);
  }, []);

  const tickUpgrades = useCallback(() => {
    const s = state.current;
    const session = sessionRef.current;
    if (s.upgradeEnabled && session) {
      const now = Date.now();
      for (const [entryId, at] of [...s.issued]) {
        // THC-S16b: ask n (0-based) fires UPGRADE_SCHEDULE_MS[n] after the
        // handle issue time; the issue time survives non-Direct answers.
        const asks = s.attempts.get(entryId) ?? 0;
        const deadline = THUMBNAIL_UPGRADE_SCHEDULE_MS[asks];
        if (deadline === undefined) {
          s.issued.delete(entryId);
          s.attempts.delete(entryId);
          continue;
        }
        if (now - at < deadline) continue;
        // Skipped while loaded, away, already queued or in flight; the entry
        // keeps its issue time and is re-checked on a later tick.
        if (s.loaded.has(entryId) || !s.targets.has(entryId) || s.upgrade.has(entryId) || upgradeInFlight(s, entryId)) continue;
        // Only a tile still holding its handle URL is upgraded; one whose URL
        // dropped (error / re-issue) is served by the normal uncached send.
        if (thumbnailUrlCache.hasUrl(session, entryId, s.targets.get(entryId))) {
          s.upgrade.add(entryId);
        }
      }
      pump();
    }
    scheduleUpgradeTick();
  }, [pump, scheduleUpgradeTick]);
  upgradeTickRef.current = tickUpgrades;

  const onVisibleEntriesChange = useCallback((visibleItems: readonly CollectionEntry[]) => {
    const s = state.current;
    const session = sessionRef.current;
    const currentKey = keyRef.current;
    if (s.session !== session) {
      if (s.timer) clearTimeout(s.timer);
      s.timer = undefined;
      if (s.upgradeTimer) clearTimeout(s.upgradeTimer);
      s.upgradeTimer = undefined;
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
      // THC-S16: the upgrade state is per (session, view) as well.
      s.loaded.clear();
      s.issued.clear();
      s.attempts.clear();
      s.upgrade.clear();
      s.upgradeSent.clear();
      clearSoftRetries(s);
      s.sent = false;
      s.lastSendAt = 0;
    }
    if (s.key !== currentKey) {
      // THC-B11: the URL cache survives a folder/page switch; reset per-view
      // bookkeeping (including any stale in-flight pending ids) so returning to
      // a kept-alive view always dispatches missing thumbnails immediately.
      if (s.timer) clearTimeout(s.timer);
      s.timer = undefined;
      // THC-S16b: the schedule state (issue times + attempt counts) resets
      // with retried, so a folder revisit re-arms from the next handle issue.
      if (s.upgradeTimer) clearTimeout(s.upgradeTimer);
      s.upgradeTimer = undefined;
      s.key = currentKey;
      // THC-S16c: the screen's t0 is the key change itself; only opt-in views measure.
      if (s.upgradeEnabled) meterRef.current?.startScreen(performance.now());
      s.sent = false;
      s.lastSendAt = 0;
      s.pending.clear();
      s.retried.clear();
      s.retry.clear();
      s.cancelBarriers.clear();
      s.queried.clear();
      s.loaded.clear();
      s.issued.clear();
      s.attempts.clear();
      s.upgrade.clear();
      s.upgradeSent.clear();
      clearSoftRetries(s);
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
    // THC-S18 (a): a tile that scrolled away drops its pending soft retry.
    for (const id of [...s.softTried.keys(), ...s.softTimers.keys()]) {
      if (!targets.has(id)) forgetSoftRetry(s, id);
    }
    // THC-S16b: a tile that scrolled away leaves the upgrade machinery
    // entirely (queue, issue time and attempt count); a fresh handle answer
    // after a revisit re-arms the schedule from its new issue time.
    for (const id of s.upgrade) {
      if (!targets.has(id)) s.upgrade.delete(id);
    }
    for (const id of [...s.issued.keys()]) {
      if (!targets.has(id)) s.issued.delete(id);
    }
    for (const id of [...s.attempts.keys()]) {
      if (!targets.has(id)) s.attempts.delete(id);
    }
    s.targets = targets;
    // THC-S16c: newly appearing targets inside the window join the first screen.
    if (s.upgradeEnabled) meterRef.current?.noteTargets(targets.keys(), performance.now());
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
   * THC-S18 (a): a DIRECT url gets one soft re-load of the same url first.
   * The diag line carries the entry id only — never the URL (THC-B08).
   */
  const onThumbnailError = useCallback(
    (entryId: string, url: string) => {
      const s = state.current;
      const session = sessionRef.current;
      if (!session) return;
      const kind = isHandleUrl(url) ? "handle" : "direct";
      const modifiedAt = normalized(s.targets.get(entryId));
      // THC-S18 (a): a handle never soft-retries (its 404 is ours to fix) and
      // only the FIRST error of a direct URL does — a second error of the same
      // URL is a real failure and takes the retry path below.
      const soft =
        kind === "direct" &&
        s.targets.has(entryId) &&
        !s.retried.has(entryId) &&
        s.softTried.get(entryId) !== url;
      emitDiag(
        "warn",
        `img_error entry=${entryId} retried=${s.retried.has(entryId)} in_targets=${s.targets.has(entryId)} kind=${kind} soft=${soft ? 1 : 0}`,
      );
      thumbnailUrlCache.dropUrl(session, entryId);
      if (soft) {
        // The img element is gone with the URL, so re-setting the SAME url
        // re-mounts it and the browser re-requests: no consumer change needed.
        forgetSoftRetry(s, entryId);
        s.softTried.set(entryId, url);
        s.softTimers.set(
          entryId,
          setTimeout(() => {
            const current = state.current;
            current.softTimers.delete(entryId);
            if (current.session !== session || !current.targets.has(entryId)) return;
            if (normalized(current.targets.get(entryId)) !== modifiedAt) return;
            if (current.loaded.has(entryId)) return;
            // A racing answer (handle or a re-signed link) owns the tile now.
            if (thumbnailUrlCache.hasUrl(session, entryId, modifiedAt)) return;
            thumbnailUrlCache.setUrl(session, entryId, modifiedAt, url);
          }, THUMBNAIL_SOFT_RETRY_MS),
        );
        return;
      }
      forgetSoftRetry(s, entryId);
      if (s.retried.has(entryId) || !s.targets.has(entryId)) return;
      s.retried.add(entryId);
      s.pending.delete(entryId);
      s.retry.add(entryId);
      // THC-S16: the retry path takes over; the S14 flow (retry, not cancel)
      // continues after an upgrade swap. THC-S16b: the schedule is forgotten.
      s.issued.delete(entryId);
      s.attempts.delete(entryId);
      s.upgrade.delete(entryId);
      // Hand the cancel to the batch as a barrier: the coalesced send must
      // still land AFTER this cancelThumbnails (async Tauri IPC would
      // otherwise be able to cancel the freshly issued retry handle).
      const cancel = portRef.current.cancelThumbnails?.({ expectedSessionId: session, entryIds: [entryId] });
      if (cancel) s.cancelBarriers.set(entryId, cancel.catch(() => {}));
      pump();
    },
    [pump],
  );

  /**
   * THC-S16: wired from the consumers' img `onLoad` (like onThumbnailError).
   * A tile that has loaded is never upgraded; a loaded answer never swaps.
   * THC-S16b: loading also ends the retry schedule.
   */
  const onThumbnailLoad = useCallback((entryId: string) => {
    const s = state.current;
    s.loaded.add(entryId);
    forgetSoftRetry(s, entryId);
    s.issued.delete(entryId);
    s.attempts.delete(entryId);
    s.upgrade.delete(entryId);
    // THC-S16c: a tile whose current URL is not our handle came from the CDN.
    if (s.upgradeEnabled) {
      const url = thumbnailUrlCache.getUrl(sessionRef.current, entryId, s.targets.get(entryId));
      meterRef.current?.noteLoad(
        entryId,
        url !== undefined && !url.includes("mypikpak-thumb"),
        performance.now(),
      );
    }
  }, []);

  useEffect(
    () => () => {
      if (state.current.timer) clearTimeout(state.current.timer);
      if (state.current.upgradeTimer) clearTimeout(state.current.upgradeTimer);
      state.current.upgradeTimer = undefined;
      clearSoftRetries(state.current);
      // THC-S16c: an unfinished screen is reported once on unmount, then all its timers die.
      meterRef.current?.dispose();
    },
    [],
  );

  return {
    thumbnailUrls,
    folderPreviews,
    onVisibleEntriesChange,
    onThumbnailError,
    onThumbnailLoad,
  };
}