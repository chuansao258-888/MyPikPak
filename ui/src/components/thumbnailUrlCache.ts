import type { CollectionPreviewChild } from "./FileCard";
import { clearKeptThumbnailImages } from "./thumbnailImageKeeper";

/**
 * THC-B11: one session-scoped LRU shared by every thumbnail consumer (Files,
 * Recent, Starred, search, collections). Keeping it outside React state is what
 * makes a revisited folder's first render synchronous: the URL is read during
 * render, not after an effect.
 */
export const THUMBNAIL_URL_CACHE_CAPACITY = 2_048;

type ModifiedAt = string | null | undefined;

/**
 * THC-S16d: one canonical form for modifiedAt in every thumbnail cache key, so
 * the local snapshot (`…Z`) and the network page (`…+08:00`) of the same instant
 * hit the same entry. Matches the host's `normalize_modified_at`:
 * epoch-milliseconds string; all-digit strings unchanged; unparseable kept verbatim.
 */
export function canonicalModifiedAt(value: string | null | undefined): string | null {
  if (value === null || value === undefined) return null;
  if (/^\d+$/.test(value)) return value;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? String(parsed) : value;
}

export interface UrlCacheEntry {
  id: string;
  modifiedAt: ModifiedAt;
  url: string;
  /** COL-3g: rendition size; omitted means the grid rendition. Size is part of the cache key. */
  size?: string;
}

export interface PreviewCacheEntry {
  id: string;
  modifiedAt: ModifiedAt;
  children: CollectionPreviewChild[];
}

interface UrlRecord {
  kind: "url";
  id: string;
  modifiedAt: string | null;
  url: string;
  size?: string;
}

interface PreviewRecord {
  kind: "preview";
  id: string;
  modifiedAt: string | null;
  children: CollectionPreviewChild[];
}

type CacheRecord = UrlRecord | PreviewRecord;

const EMPTY_URLS: ReadonlyMap<string, string> = new Map();
const EMPTY_PREVIEWS: ReadonlyMap<string, CollectionPreviewChild[]> = new Map();

// COL-3g: the rendition size is part of every URL cache key; "" is the grid rendition.
const urlKey = (id: string, modifiedAt: ModifiedAt, size?: string) => `url\u0000${size ?? ""}\u0000${id}\u0000${canonicalModifiedAt(modifiedAt) ?? ""}`;
const previewKey = (id: string, modifiedAt: ModifiedAt) => `preview\u0000${id}\u0000${canonicalModifiedAt(modifiedAt) ?? ""}`;

function samePreviewChildren(left: readonly CollectionPreviewChild[], right: readonly CollectionPreviewChild[]): boolean {
  if (left === right) return true;
  if (left.length !== right.length) return false;
  return left.every((child, index) => {
    const other = right[index];
    return Boolean(other) && other!.id === child.id && other!.category === child.category
      && canonicalModifiedAt(other!.modifiedAt) === canonicalModifiedAt(child.modifiedAt);
  });
}

class ThumbnailUrlCache {
  private session = "";
  private records = new Map<string, CacheRecord>();
  private version = 0;
  // FE-PERF-02: urls and previews are rebuilt independently. A thumbnail URL
  // arriving must not allocate a new previews Map (and vice versa), otherwise
  // every URL batch would invalidate FilesPage's collectionItems memo.
  private urlsDirty = true;
  private previewsDirty = true;
  private urls: ReadonlyMap<string, string> = EMPTY_URLS;
  private previews: ReadonlyMap<string, CollectionPreviewChild[]> = EMPTY_PREVIEWS;
  private listeners = new Set<() => void>();

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  getVersion = () => this.version;

  /** Clears once per session, including an account switch carried by a new session. */
  useSession(sessionId: string) {
    if (this.session === sessionId) return;
    this.session = sessionId;
    this.records.clear();
    clearKeptThumbnailImages();
    this.urlsDirty = true;
    this.previewsDirty = true;
    this.version++;
  }

  getUrl(sessionId: string, id: string, modifiedAt: ModifiedAt, size?: string): string | undefined {
    if (sessionId !== this.session) return undefined;
    const record = this.read(urlKey(id, modifiedAt, size));
    return record?.kind === "url" ? record.url : undefined;
  }

  hasUrl(sessionId: string, id: string, modifiedAt: ModifiedAt, size?: string): boolean {
    return sessionId === this.session && this.records.has(urlKey(id, modifiedAt, size));
  }

  setUrl(sessionId: string, id: string, modifiedAt: ModifiedAt, url: string, size?: string) {
    this.setUrls(sessionId, [{ id, modifiedAt, url, size }]);
  }

  /** FE-PERF-02: one IPC response = one version bump + one listener notification. */
  setUrls(sessionId: string, entries: readonly UrlCacheEntry[]) {
    if (sessionId !== this.session) return;
    let changed = false;
    for (const entry of entries) {
      const key = urlKey(entry.id, entry.modifiedAt, entry.size);
      const current = this.records.get(key);
      if (current?.kind === "url" && current.url === entry.url) continue;
      this.commit(key, {
        kind: "url",
        id: entry.id,
        modifiedAt: entry.modifiedAt ?? null,
        url: entry.url,
        size: entry.size,
      });
      changed = true;
    }
    if (changed) {
      this.urlsDirty = true;
      this.publish();
    }
  }

  getPreview(sessionId: string, id: string, modifiedAt: ModifiedAt): CollectionPreviewChild[] | undefined {
    if (sessionId !== this.session) return undefined;
    const key = previewKey(id, modifiedAt);
    const record = this.read(key);
    return record?.kind === "preview" ? record.children : undefined;
  }

  hasPreview(sessionId: string, id: string, modifiedAt: ModifiedAt): boolean {
    return sessionId === this.session && this.records.has(previewKey(id, modifiedAt));
  }

  setPreview(sessionId: string, id: string, modifiedAt: ModifiedAt, children: CollectionPreviewChild[]) {
    this.setPreviews(sessionId, [{ id, modifiedAt, children }]);
  }

  /** FE-PERF-02: one folderPreviews response = one version bump + one listener notification.
   *  FE-PERF-02b: an answer that repeats the known children publishes nothing — a
   *  repaint here re-creates the folder-preview snapshot, the list items and the
   *  visible-thumbnail batch, which must not feed itself. */
  setPreviews(sessionId: string, entries: readonly PreviewCacheEntry[]) {
    if (sessionId !== this.session) return;
    let changed = false;
    for (const entry of entries) {
      const key = previewKey(entry.id, entry.modifiedAt);
      const current = this.records.get(key);
      if (current?.kind === "preview" && samePreviewChildren(current.children, entry.children)) continue;
      this.commit(key, {
        kind: "preview",
        id: entry.id,
        modifiedAt: entry.modifiedAt ?? null,
        children: entry.children,
      });
      changed = true;
    }
    if (changed) {
      this.previewsDirty = true;
      this.publish();
    }
  }

  /** An <img> error drops every version of the entry; the caller re-requests once.
   *  COL-3g: with an explicit `size`, only that rendition is dropped. */
  dropUrl(sessionId: string, id: string, size?: string) {
    if (sessionId !== this.session) return;
    let changed = false;
    for (const [key, record] of this.records) {
      if (record.kind === "url" && record.id === id && (size === undefined || record.size === size)) {
        this.records.delete(key);
        changed = true;
      }
    }
    if (changed) {
      this.urlsDirty = true;
      this.publish();
    }
  }

  urlsSnapshot = (sessionId: string): ReadonlyMap<string, string> => {
    if (sessionId !== this.session) return EMPTY_URLS;
    if (this.urlsDirty) {
      const urls = new Map<string, string>();
      for (const record of this.records.values()) {
        // COL-3g: the snapshot carries grid renditions only; sized covers are read per entry.
        if (record.kind === "url" && record.size === undefined) urls.set(record.id, record.url);
      }
      this.urls = urls;
      this.urlsDirty = false;
    }
    return this.urls;
  };

  previewsSnapshot = (sessionId: string): ReadonlyMap<string, CollectionPreviewChild[]> => {
    if (sessionId !== this.session) return EMPTY_PREVIEWS;
    if (this.previewsDirty) {
      const previews = new Map<string, CollectionPreviewChild[]>();
      for (const record of this.records.values()) {
        if (record.kind === "preview") previews.set(record.id, record.children);
      }
      this.previews = previews;
      this.previewsDirty = false;
    }
    return this.previews;
  };

  /** Test isolation: forget the current session without touching anything else. */
  reset() {
    this.session = "";
    this.records.clear();
    clearKeptThumbnailImages();
    this.urlsDirty = true;
    this.previewsDirty = true;
    this.version++;
  }

  private read(key: string): CacheRecord | undefined {
    const record = this.records.get(key);
    if (!record) return undefined;
    this.records.delete(key);
    this.records.set(key, record);
    return record;
  }

  private commit(key: string, record: CacheRecord) {
    this.records.delete(key);
    this.records.set(key, record);
    while (this.records.size > THUMBNAIL_URL_CACHE_CAPACITY) {
      const oldest = this.records.keys().next();
      if (oldest.done) break;
      const evicted = this.records.get(oldest.value);
      this.records.delete(oldest.value);
      if (evicted?.kind === "url") this.urlsDirty = true;
      else if (evicted?.kind === "preview") this.previewsDirty = true;
    }
  }

  private publish() {
    this.version++;
    for (const listener of this.listeners) listener();
  }
}

export const thumbnailUrlCache = new ThumbnailUrlCache();