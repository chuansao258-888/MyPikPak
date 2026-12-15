import type { DriveEntry } from "./drive";

export type WorkCoverage = "complete" | "partial" | "none";
export interface WorkCover { entryId: string; modifiedAt: string | null; source: "manual" | "auto" | "videoFrame" }
/** LUR2-16/17: `updatedAtMs` arrives from the summary DTO; until both ends
 *  ship together the UI treats it as optional and sorts unknowns first-ish
 *  with `?? 0`. */
export interface WorkResume { entryId: string; positionMs: number; durationMs: number | null; updatedAtMs?: number }
export interface WorkSummary {
  folderId: string; coverage: WorkCoverage; isWork: boolean; videoCount: number; imageCount: number;
  subtitleCount: number; countsTruncated: boolean; cover: WorkCover | null; firstVideoId: string | null; resume: WorkResume | null;
}
export interface WorkVideo { entry: DriveEntry; subtitleEntryIds: string[]; history: { positionMs: number; durationMs: number | null; status: string } | null }
export interface WorkDetail {
  folderId: string; coverage: WorkCoverage; cover: WorkCover | null; totalSizeBytes: number;
  videos: WorkVideo[]; stills: DriveEntry[]; subfolders: DriveEntry[]; others: DriveEntry[]; alsoIn: string[];
}
export interface CollectionWorksPort {
  workSummaries(input: { expectedSessionId: string; folderIds: string[] }): Promise<WorkSummary[]>;
  workDetail(input: { expectedSessionId: string; folderId: string }): Promise<WorkDetail>;
  setWorkCover(input: { expectedSessionId: string; folderId: string; imageEntryId: string | null }): Promise<{ cover: WorkCover | null }>;
  /** COL-3g-4: original bytes of an image cover behind a window-fenced handle. */
  workCoverImage?(input: { expectedSessionId: string; entryId: string; modifiedAt?: string | null }): Promise<{ url: string }>;
}
