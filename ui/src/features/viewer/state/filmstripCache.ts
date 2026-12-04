export const FILMSTRIP_BUFFER = 4;
export const THUMB_CACHE_MAX_ITEMS = 64;
export const THUMB_CACHE_MAX_BYTES = 16 * 1024 * 1024;
export const PREFETCH_RADIUS = 2;
export const THUMB_DEFAULT_BYTES = 64 * 1024;

export interface CachedThumbEntry {
  entryId: string;
  blobUrl: string;
  byteSize: number;
}

export class FilmstripThumbnailCache {
  private readonly entries = new Map<string, CachedThumbEntry>();
  private totalBytes = 0;

  constructor(
    private readonly maxItems = THUMB_CACHE_MAX_ITEMS,
    private readonly maxBytes = THUMB_CACHE_MAX_BYTES,
    private readonly onEvict?: (blobUrl: string, entryId: string) => void,
  ) {}

  get size(): number {
    return this.entries.size;
  }

  get bytes(): number {
    return this.totalBytes;
  }

  has(entryId: string): boolean {
    return this.entries.has(entryId);
  }

  // VWR-B16: read-only lookup; unlike get() it does not touch LRU recency and
  // never transfers ownership of the blob URL to the caller.
  peek(entryId: string): CachedThumbEntry | undefined {
    return this.entries.get(entryId);
  }

  get(entryId: string): CachedThumbEntry | undefined {
    const found = this.entries.get(entryId);
    if (!found) return undefined;
    // Refresh LRU recency by moving to tail of Map insertion order.
    this.entries.delete(entryId);
    this.entries.set(entryId, found);
    return found;
  }

  set(
    entryId: string,
    blobUrl: string,
    byteSize = THUMB_DEFAULT_BYTES,
    protectedIds?: ReadonlySet<string>,
  ): void {
    const safeBytes = Number.isFinite(byteSize) && byteSize > 0 ? byteSize : THUMB_DEFAULT_BYTES;
    const existing = this.entries.get(entryId);
    if (existing) {
      this.entries.delete(entryId);
      this.totalBytes -= existing.byteSize;
      if (existing.blobUrl !== blobUrl) {
        this.onEvict?.(existing.blobUrl, entryId);
      }
    }

    this.entries.set(entryId, { entryId, blobUrl, byteSize: safeBytes });
    this.totalBytes += safeBytes;
    this.evictIfNeeded(entryId, protectedIds);
  }

  delete(entryId: string): void {
    const existing = this.entries.get(entryId);
    if (!existing) return;
    this.entries.delete(entryId);
    this.totalBytes -= existing.byteSize;
    this.onEvict?.(existing.blobUrl, entryId);
  }

  clear(): void {
    for (const [entryId, entry] of this.entries.entries()) {
      this.onEvict?.(entry.blobUrl, entryId);
    }
    this.entries.clear();
    this.totalBytes = 0;
  }

  private evictIfNeeded(justInsertedId: string, protectedIds?: ReadonlySet<string>): void {
    while (this.entries.size > this.maxItems || this.totalBytes > this.maxBytes) {
      let evictedKey: string | null = null;
      for (const candidateKey of this.entries.keys()) {
        if (candidateKey === justInsertedId) continue;
        if (protectedIds?.has(candidateKey)) continue;
        evictedKey = candidateKey;
        break;
      }
      if (!evictedKey) {
        // Fallback: if all other entries are protected, evict oldest non-justInserted or oldest.
        for (const candidateKey of this.entries.keys()) {
          if (candidateKey !== justInsertedId) {
            evictedKey = candidateKey;
            break;
          }
        }
      }
      if (!evictedKey) break;
      const evicted = this.entries.get(evictedKey);
      if (!evicted) break;
      this.entries.delete(evictedKey);
      this.totalBytes -= evicted.byteSize;
      this.onEvict?.(evicted.blobUrl, evictedKey);
    }
  }
}

export function computeFilmstripWindow(
  totalItems: number,
  groupIndex: number,
  groupSize: number,
  buffer = FILMSTRIP_BUFFER,
): { start: number; end: number } {
  if (totalItems <= 0 || groupSize <= 0) {
    return { start: 0, end: -1 };
  }
  const visibleStart = Math.max(0, groupIndex * groupSize);
  const visibleEnd = Math.min(totalItems - 1, visibleStart + groupSize - 1);
  return {
    start: Math.max(0, visibleStart - buffer),
    end: Math.min(totalItems - 1, visibleEnd + buffer),
  };
}

export function computePrefetchIndices(
  currentIndex: number,
  totalItems: number,
  radius = PREFETCH_RADIUS,
): number[] {
  if (totalItems <= 0 || currentIndex < 0 || currentIndex >= totalItems) {
    return [];
  }
  const targets: number[] = [];
  for (let delta = 1; delta <= radius; delta += 1) {
    if (currentIndex + delta < totalItems) targets.push(currentIndex + delta);
    if (currentIndex - delta >= 0) targets.push(currentIndex - delta);
  }
  return targets;
}
