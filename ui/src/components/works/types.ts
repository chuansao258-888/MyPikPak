import type { SharedDriveEntry } from "../SharedDriveEntry";
export type { SharedDriveEntry as DriveEntry } from "../SharedDriveEntry";
export interface WorkCover { entryId: string; modifiedAt: string | null; source: "manual" | "auto" | "videoFrame" }
export interface WorkResume { entryId: string; positionMs: number; durationMs: number | null; updatedAtMs: number }
export interface WorkSummary { folderId: string; coverage: "complete" | "partial" | "none"; isWork: boolean; videoCount: number; imageCount: number; subtitleCount: number; countsTruncated: boolean; cover: WorkCover | null; firstVideoId: string | null; resume: WorkResume | null }
export interface WorkVideo { entry: SharedDriveEntry; subtitleEntryIds: string[]; history: { positionMs: number; durationMs: number | null; status: string } | null }
export interface WorkDetail { folderId: string; coverage: "complete" | "partial" | "none"; cover: WorkCover | null; totalSizeBytes: number; videos: WorkVideo[]; stills: SharedDriveEntry[]; subfolders: SharedDriveEntry[]; others: SharedDriveEntry[]; alsoIn: string[] }

export interface WorkReelsLabels {
  title: string;
  finished: string;
  seen: (time: string) => string;
  subtitle: string;
  playAria: (name: string) => string;
}

export interface WorkStillsLabels {
  title: string;
  aria: string;
  itemAria: (name: string) => string;
  menuLabel: string;
  open: string;
  reveal: string;
  setCover: string;
}

export interface WorkPageLabels {
  coverAria: string;
  loadingWork: string;
  videoCount: (count: number) => string;
  subtitleCount: (count: number) => string;
  stillCount: (count: number) => string;
  alsoIn: string;
  menuLabel: string;
  reveal: string;
  setCover: string;
  resetCover: string;
  removeFromCollection: string;
  resume: (name: string, time: string) => string;
  continuePlay: string;
  play: string;
  addToCollection: string;
  download: string;
  moreAria: string;
  othersToggle: (count: number) => string;
  reels: WorkReelsLabels;
  stills: WorkStillsLabels;
  otherFilesLabels: {
    collectionAriaLabel: string;
    colName: string;
    colSize: string;
    colModified: string;
    folderKindLabel: string;
    starredLabel: string;
    selectItemLabel?: (name: string) => string;
    pinnedLabel?: string;
    pinnedStarredLabel?: string;
  };
  unknown: string;
  folderKind: string;
}

export interface PosterCardLabels {
  openAria: (name: string) => string;
  playAria: (name: string) => string;
  videoFrame: string;
  metaVideo: string;
  metaImage: string;
  metaFolder: string;
  videoCount: (count: number | string) => string;
}

export interface PosterWallLabels extends PosterCardLabels {
  anchorMissing: string;
  listAria: string;
}
