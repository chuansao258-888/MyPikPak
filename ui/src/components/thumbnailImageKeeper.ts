/**
 * THC-B20: the browser drops the picture of a tile that left the page at its next
 * memory clean-up, so the app holds one `Image` for each address it showed last.
 * Only addresses that already loaded in this document come here: holding one
 * requests nothing.
 */
export const KEPT_THUMBNAIL_IMAGES = 256;

// Insertion order is the age: the first key was shown longest ago.
const kept = new Map<string, HTMLImageElement>();

export function keepThumbnailImage(url: string): void {
  let image = kept.get(url);
  if (image) {
    kept.delete(url);
  } else {
    image = new Image();
    image.src = url;
  }
  kept.set(url, image);
  if (kept.size > KEPT_THUMBNAIL_IMAGES) kept.delete(kept.keys().next().value!);
}

export function dropThumbnailImage(url: string): void {
  kept.delete(url);
}

export function clearKeptThumbnailImages(): void {
  kept.clear();
}

export function isThumbnailImageKept(url: string): boolean {
  return kept.has(url);
}
