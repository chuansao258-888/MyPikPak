import type { DriveEntry } from "../../../domain/drive";
import type { LibraryWork } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

/** LC-14: code, title, folder name; never the folder id. */
export function libraryWorkLabel(work?: LibraryWork): string {
  return work?.manualCode || work?.code || work?.title || work?.folderName || zhCN.library.unnamedWork;
}

export function libraryWorkEntry(work: LibraryWork): DriveEntry {
  return { id: work.folderId, name: libraryWorkLabel(work), kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
}
