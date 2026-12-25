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

/**
 * SHR-03 `file_kind` decides the icon when the server states it; older rows
 * without a kind fall back to the name/count inference.
 */
export function shareEntryVisual(name: string, fileCount: number | null, entryKind?: "file" | "folder" | null): EntryVisual {
  // A multi-item share keeps the group (folder) visual: its file_kind describes only one entry.
  if (fileCount !== null && fileCount > 1) return entryVisual("folder");
  if (entryKind === "folder") return entryVisual("folder");
  if (entryKind === "file") return entryVisual("file", nameCategory(name));
  return entryVisual("file", nameCategory(name));
}

/** Resolve icon and tile style for named entries without server metadata (e.g. archive entries). */
export function entryVisualForName(name: string, kind: "file" | "folder" = "file"): EntryVisual {
  return kind === "folder" ? visualByCategory.folder : entryVisual("file", nameCategory(name));
}

function nameCategory(name: string): DriveCategory {
  const lowerName = name.toLowerCase();
  return suffixCategory.find(([suffix]) => lowerName.endsWith(suffix))?.[1] ?? "other";
}
