import type { PlaybackImageResult } from "./types";

export const IMAGE_LRU_MAX_BYTES = 256 * 1024 * 1024;

interface CachedImageEntry {
  key: string;
  result: PlaybackImageResult;
  byteSize: number;
}

export function imageCacheKey(entryId: string, modifiedAt?: string | null): string {
  return `${entryId}\0${modifiedAt ?? ""}`;
}

export class ImageLruCache {
  private readonly entries = new Map<string, CachedImageEntry>();
  private totalBytes = 0;

  constructor(
    private readonly maxBytes = IMAGE_LRU_MAX_BYTES,
    private readonly onEvict?: (blobUrl: string, key: string) => void,
  ) {}

  get bytes(): number {
    return this.totalBytes;
  }

  get size(): number {
    return this.entries.size;
  }

  has(key: string): boolean {
    return this.entries.has(key);
  }

  hasBlobUrl(blobUrl: string): boolean {
    for (const entry of this.entries.values()) {
      if (entry.result.blobUrl === blobUrl) return true;
    }
    return false;
  }

  get(key: string): PlaybackImageResult | undefined {
    const found = this.entries.get(key);
    if (!found) return undefined;
    // Refresh LRU recency by moving to tail of Map insertion order.
    this.entries.delete(key);
    this.entries.set(key, found);
    return found.result;
  }

  set(
    key: string,
    result: PlaybackImageResult,
    byteSize = 0,
    protectedKey?: string,
  ): void {
    const safeBytes = Number.isFinite(byteSize) && byteSize > 0 ? byteSize : 0;
    if (safeBytes > this.maxBytes) {
      return;
    }
    const existing = this.entries.get(key);
    if (existing) {
      this.entries.delete(key);
      this.totalBytes -= existing.byteSize;
      if (existing.result.blobUrl !== result.blobUrl) {
        this.onEvict?.(existing.result.blobUrl, key);
      }
    }

    this.entries.set(key, { key, result, byteSize: safeBytes });
    this.totalBytes += safeBytes;
    this.evictIfNeeded(key, protectedKey);
  }

  clear(): void {
    for (const [key, entry] of this.entries.entries()) {
      this.onEvict?.(entry.result.blobUrl, key);
    }
    this.entries.clear();
    this.totalBytes = 0;
  }

  private evictIfNeeded(justInsertedKey: string, protectedKey?: string): void {
    while (this.totalBytes > this.maxBytes) {
      let evictedKey: string | null = null;
      for (const candidateKey of this.entries.keys()) {
        if (candidateKey === justInsertedKey || candidateKey === protectedKey) continue;
        evictedKey = candidateKey;
        break;
      }
      if (!evictedKey) {
        for (const candidateKey of this.entries.keys()) {
          if (candidateKey !== justInsertedKey) {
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
      this.onEvict?.(evicted.result.blobUrl, evictedKey);
    }
  }
}
