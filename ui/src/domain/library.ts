import type { DriveEntry } from "./drive";

export type LibraryWorkState = "unscraped" | "noCode" | "scraped" | "nfo" | "nfoInvalid" | "failed" | "missing" | "outside";
export interface LibraryRoot { rootId: string; contentKind: "jav"; addedAtMs: number }
export interface LibraryWork { folderId: string; rootId: string; state: LibraryWorkState; visible: boolean; code: string | null; manualCode: string | null; title: string | null; releaseDate: string | null; discoveredAtMs: number }
export interface LibraryFacetFilter { actorIds: number[]; tagIds: number[]; seriesId: number | null; studioId: number | null; labelId: number | null; state: "unscraped" | "failed" | null }
export type LibrarySort = "added" | "releaseDate" | "code" | "title";
export interface LibraryWorkPage { works: LibraryWork[]; nextCursor: string | null; total: number }
export interface LibraryFacetValue { entityId: number; name: string; count: number; avatarEntryId: string | null }
export interface ScrapeCandidate {
  candidateId: string;
  title: string;
  cover: "dmm_official_hd" | "dmm_probed" | "mgstage_official" | "no_official_cover";
  tags: number;
  actors: number;
  directors: number;
  fields: string[];
}
export type ScrapeOutcome =
  | { kind: "matched"; value: ScrapeCandidate }
  | { kind: "ambiguous"; value: ScrapeCandidate[] }
  | { kind: "not_found" }
  | { kind: "failed"; value: string };
export interface ScrapeProgress {
  sessionId: string;
  jobId: string;
  folderId: string;
  outcome: ScrapeOutcome;
}
export interface LibraryWriteOp {
  opId: string;
  folderId: string;
  step: "organize" | "upload" | "replace" | "rename" | "commit" | "done" | "failed";
  error: string | null;
}
export type WriteProgress = LibraryWriteOp & { sessionId: string; jobId: string };
type Session = { expectedSessionId: string };
type Job = Session & { jobId: string };
export interface LibraryScrapePort {
  scrapePreview(input: Session & { requestId: string; folderIds: string[] }): Promise<{ jobId: string }>;
  scrapeChoose(input: Job & { folderId: string; candidateId: string }): Promise<void>;
  scrapeCancel(input: Job): Promise<void>;
  scrapeCommit(input: Job & { folderIds: string[]; overwriteCover: boolean }): Promise<{ opIds: string[] }>;
  writeOpsList(input: Session): Promise<LibraryWriteOp[]>;
  writeRetry(input: Session & { opId: string }): Promise<void>;
  writeDiscard(input: Session & { opId: string }): Promise<void>;
  onScrapeProgress(handler: (event: ScrapeProgress) => void): Promise<() => void>;
  onWriteProgress(handler: (event: WriteProgress) => void): Promise<() => void>;
}

export interface LibraryPort extends LibraryScrapePort {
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
  const name = work.title ?? work.manualCode ?? work.code ?? work.folderId;
  return { id: work.folderId, name, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
}
