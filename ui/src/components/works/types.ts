import type { SharedDriveEntry } from "../SharedDriveEntry";
export type { SharedDriveEntry as DriveEntry } from "../SharedDriveEntry";
export interface WorkCover { entryId: string; modifiedAt: string | null; source: "manual" | "auto" | "videoFrame" }
export interface WorkResume { entryId: string; positionMs: number; durationMs: number | null; updatedAtMs: number }
export interface WorkSummary { folderId: string; coverage: "complete" | "partial" | "none"; isWork: boolean; videoCount: number; imageCount: number; subtitleCount: number; countsTruncated: boolean; cover: WorkCover | null; firstVideoId: string | null; resume: WorkResume | null }
export interface WorkVideo { entry: SharedDriveEntry; subtitleEntryIds: string[]; history: { positionMs: number; durationMs: number | null; status: string } | null }
export interface WorkDetail { folderId: string; coverage: "complete" | "partial" | "none"; cover: WorkCover | null; totalSizeBytes: number; videos: WorkVideo[]; stills: SharedDriveEntry[]; subfolders: SharedDriveEntry[]; others: SharedDriveEntry[]; alsoIn: string[] }
