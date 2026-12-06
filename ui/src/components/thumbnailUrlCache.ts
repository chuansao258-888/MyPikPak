import type { CollectionPreviewChild } from "./FileCard";

/**
 * THC-B11: one session-scoped LRU shared by every thumbnail consumer (Files,
 * Recent, Starred, search, collections). Keeping it outside React state is what
 * makes a revisited folder's first render synchronous: the URL is read during
 * render, not after an effect.
 */
export const THUMBNAIL_URL_CACHE_CAPACITY = 2_048;

type ModifiedAt = string | null | undefined;

export interface UrlCacheEntry {
  id: string;
  modifiedAt: ModifiedAt;
  url: string;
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

const urlKey = (id: string, modifiedAt: ModifiedAt) => `url\u0000${id}\u0000${modifiedAt ?? ""}`;
const previewKey = (id: string, modifiedAt: ModifiedAt) => `preview\u0000${id}\u0000${modifiedAt ?? ""}`;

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
    this.urlsDirty = true;
    this.previewsDirty = true;
    this.version++;
  }

  getUrl(sessionId: string, id: string, modifiedAt: ModifiedAt): string | undefined {
    if (sessionId !== this.session) return undefined;
    const record = this.read(urlKey(id, modifiedAt));
    return record?.kind === "url" ? record.url : undefined;
  }

  hasUrl(sessionId: string, id: string, modifiedAt: ModifiedAt): boolean {
    return sessionId === this.session && this.records.has(urlKey(id, modifiedAt));
  }

  setUrl(sessionId: string, id: string, modifiedAt: ModifiedAt, url: string) {
    this.setUrls(sessionId, [{ id, modifiedAt, url }]);
  }

  /** FE-PERF-02: one IPC response = one version bump + one listener notification. */
  setUrls(sessionId: string, entries: readonly UrlCacheEntry[]) {
    if (sessionId !== this.session) return;
    let changed = false;
    for (const entry of entries) {
      const key = urlKey(entry.id, entry.modifiedAt);
      const current = this.records.get(key);
      if (current?.kind === "url" && current.url === entry.url) continue;
      this.commit(key, {
        kind: "url",
        id: entry.id,
        modifiedAt: entry.modifiedAt ?? null,
        url: entry.url,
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

  /** FE-PERF-02: one folderPreviews response = one version bump + one listener notification. */
  setPreviews(sessionId: string, entries: readonly PreviewCacheEntry[]) {
    if (sessionId !== this.session) return;
    let changed = false;
    for (const entry of entries) {
      this.commit(previewKey(entry.id, entry.modifiedAt), {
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

  /** An <img> error drops every version of the entry; the caller re-requests once. */
  dropUrl(sessionId: string, id: string) {
    if (sessionId !== this.session) return;
    let changed = false;
    for (const [key, record] of this.records) {
      if (record.kind === "url" && record.id === id) {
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
        if (record.kind === "url") urls.set(record.id, record.url);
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