import type { DriveEntry } from "../../../domain/drive";
import type { LibraryWork } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

/** LC-14: title, code, folder name; never the folder id. */
export function libraryWorkLabel(work?: LibraryWork): string {
  return work?.title || work?.manualCode || work?.code || work?.folderName || zhCN.library.unnamedWork;
}

/** A work of which only the id is known yet: its name is being read, it is not unnamed. */
export function workUnread(names: ReadonlyMap<string, LibraryWork>, folderId: string, work?: LibraryWork): boolean {
  return !names.has(folderId) && !work?.rootId && !(work?.title || work?.manualCode || work?.code || work?.folderName);
}

export function libraryWorkEntry(work: LibraryWork): DriveEntry {
  return { id: work.folderId, name: libraryWorkLabel(work), kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
}
