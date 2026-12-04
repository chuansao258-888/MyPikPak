import type { CollectionPreviewChild } from "./FileCard";

/**
 * THC-B11: one session-scoped LRU shared by every thumbnail consumer (Files,
 * Recent, Starred, search, collections). Keeping it outside React state is what
 * makes a revisited folder's first render synchronous: the URL is read during
 * render, not after an effect.
 */
export const THUMBNAIL_URL_CACHE_CAPACITY = 2_048;

type ModifiedAt = string | null | undefined;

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
  private snapshotVersion = -1;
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
    this.snapshotVersion = -1;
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
    if (sessionId !== this.session) return;
    this.write(urlKey(id, modifiedAt), { kind: "url", id, modifiedAt: modifiedAt ?? null, url });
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
    if (sessionId !== this.session) return;
    this.write(previewKey(id, modifiedAt), { kind: "preview", id, modifiedAt: modifiedAt ?? null, children });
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
    if (changed) this.publish();
  }

  urlsSnapshot = (sessionId: string): ReadonlyMap<string, string> => this.snapshot(sessionId).urls;

  previewsSnapshot = (sessionId: string): ReadonlyMap<string, CollectionPreviewChild[]> =>
    this.snapshot(sessionId).previews;

  /** Test isolation: forget the current session without touching anything else. */
  reset() {
    this.session = "";
    this.records.clear();
    this.snapshotVersion = -1;
    this.version++;
  }

  private read(key: string): CacheRecord | undefined {
    const record = this.records.get(key);
    if (!record) return undefined;
    this.records.delete(key);
    this.records.set(key, record);
    return record;
  }

  private write(key: string, record: CacheRecord) {
    this.records.delete(key);
    this.records.set(key, record);
    while (this.records.size > THUMBNAIL_URL_CACHE_CAPACITY) {
      const oldest = this.records.keys().next();
      if (oldest.done) break;
      this.records.delete(oldest.value);
    }
    this.publish();
  }

  private publish() {
    this.snapshotVersion = -1;
    this.version++;
    for (const listener of this.listeners) listener();
  }

  private snapshot(sessionId: string) {
    if (sessionId !== this.session) return { urls: EMPTY_URLS, previews: EMPTY_PREVIEWS };
    if (this.snapshotVersion !== this.version) {
      const urls = new Map<string, string>();
      const previews = new Map<string, CollectionPreviewChild[]>();
      for (const record of this.records.values()) {
        if (record.kind === "url") urls.set(record.id, record.url);
        else previews.set(record.id, record.children);
      }
      this.urls = urls;
      this.previews = previews;
      this.snapshotVersion = this.version;
    }
    return { urls: this.urls, previews: this.previews };
  }
}

export const thumbnailUrlCache = new ThumbnailUrlCache();