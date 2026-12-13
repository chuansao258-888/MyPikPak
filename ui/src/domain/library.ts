import type { DriveEntry } from "./drive";

export type LibraryWorkState = "unscraped" | "noCode" | "scraped" | "nfo" | "nfoInvalid" | "failed" | "missing" | "outside";
export interface LibraryRoot { rootId: string; contentKind: "jav"; addedAtMs: number }
export interface LibraryWork { folderId: string; rootId: string; state: LibraryWorkState; visible: boolean; code: string | null; manualCode: string | null; title: string | null; releaseDate: string | null; discoveredAtMs: number }
export interface LibraryFacetFilter { actorIds: number[]; seriesId: number | null; studioId: number | null; labelIds: number[]; state: "unscraped" | "failed" | null }
export type LibrarySort = "added" | "releaseDate" | "code" | "title";
export interface LibraryWorkPage { works: LibraryWork[]; nextCursor: string | null; total: number }
export interface LibraryFacetValue { entityId: number; name: string; count: number; avatarEntryId: string | null }
export interface LibraryPort {
  rootsList(input: { expectedSessionId: string }): Promise<LibraryRoot[]>;
  rootsImport(input: { expectedSessionId: string; folderIds: string[]; contentKind: "jav" }): Promise<{ added: number; merged: number; alreadyIn: number }>;
  rootRemove(input: { expectedSessionId: string; rootId: string }): Promise<void>;
  rootsContains(input: { expectedSessionId: string; entryIds: string[] }): Promise<string[]>;
  worksPage(input: { expectedSessionId: string; filter: LibraryFacetFilter; sort: LibrarySort; cursor?: string | null; limit: number }): Promise<LibraryWorkPage>;
  facets(input: { expectedSessionId: string; filter: LibraryFacetFilter; kind: string; query?: string; limit: number }): Promise<LibraryFacetValue[]>;
  syncNow(input: { expectedSessionId: string }): Promise<[number, number]>;
  setManualCode(input: { expectedSessionId: string; folderId: string; code: string | null }): Promise<void>;
}

export function libraryWorkEntry(work: LibraryWork): DriveEntry {
  const code = work.manualCode ?? work.code ?? "待填番号";
  return { id: work.folderId, name: `${code}${work.title ? ` ${work.title}` : ""}`, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
}
