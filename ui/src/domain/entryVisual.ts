import type { DriveCategory } from "./drive";

export interface EntryVisual {
  icon: DriveCategory;
  tileClass: DriveCategory;
}

const visualByCategory: Record<DriveCategory, EntryVisual> = {
  folder: { icon: "folder", tileClass: "folder" },
  video: { icon: "video", tileClass: "video" },
  image: { icon: "image", tileClass: "image" },
  audio: { icon: "audio", tileClass: "audio" },
  doc: { icon: "doc", tileClass: "doc" },
  archive: { icon: "archive", tileClass: "archive" },
  other: { icon: "other", tileClass: "other" },
};

const suffixCategory: ReadonlyArray<readonly [string, DriveCategory]> = [
  [".mp4", "video"], [".mkv", "video"], [".mov", "video"], [".avi", "video"], [".webm", "video"],
  [".jpg", "image"], [".jpeg", "image"], [".png", "image"], [".gif", "image"], [".webp", "image"], [".heic", "image"],
  [".mp3", "audio"], [".m4a", "audio"], [".aac", "audio"], [".flac", "audio"], [".wav", "audio"],
  [".zip", "archive"], [".rar", "archive"], [".7z", "archive"], [".tar", "archive"], [".gz", "archive"],
  [".pdf", "doc"], [".doc", "doc"], [".docx", "doc"], [".txt", "doc"], [".xls", "doc"], [".xlsx", "doc"], [".ppt", "doc"], [".pptx", "doc"],
];

/** The shared entry kind/category to icon and tile treatment mapping. */
export function entryVisual(kind: string | null | undefined, category?: string | null): EntryVisual {
  if (kind === "folder") return visualByCategory.folder;
  if (kind === "torrent") return { icon: "archive", tileClass: "other" };
  if (category && category in visualByCategory) return visualByCategory[category as DriveCategory];
  return visualByCategory.other;
}

/** Shares expose a display name and child file count, but currently omit kind/category. */
export function shareEntryVisual(name: string, fileCount: number | null): EntryVisual {
  if (fileCount !== null && fileCount > 1) return entryVisual("folder");
  const lowerName = name.toLowerCase();
  const category = suffixCategory.find(([suffix]) => lowerName.endsWith(suffix))?.[1] ?? "other";
  return entryVisual("file", category);
}
