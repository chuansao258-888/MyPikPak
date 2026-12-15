import type { DriveEntry, WorkDetail } from "./types";

/** LIB-R1-2: the cover's own `DriveEntry`. Stills and videos already carry the
 *  full entry; the image cover is dropped from `stills` server-side, so fall
 *  back to a rebuilt entry from the cover fields (id/modifiedAt/source). The
 *  category follows `source`: only a `videoFrame` cover is a video, every other
 *  source is the chosen image. Returns null without a cover. */
export function resolveCoverEntry(detail: WorkDetail | null): DriveEntry | null {
  const cover = detail?.cover;
  if (!detail || !cover?.entryId) return null;
  const loaded = [...detail.videos.map((video) => video.entry), ...detail.stills].find(
    (entry) => entry.id === cover.entryId,
  );
  if (loaded) return loaded;
  return {
    id: cover.entryId,
    name: "",
    kind: "file",
    category: cover.source === "videoFrame" ? "video" : "image",
    sizeBytes: null,
    modifiedAt: cover.modifiedAt,
    starred: false,
  };
}
