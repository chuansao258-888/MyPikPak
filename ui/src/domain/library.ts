export type LibraryWorkState = "unscraped" | "noCode" | "scraped" | "nfo" | "nfoInvalid" | "failed" | "missing" | "outside";
export type LibraryEntityKind = "actor" | "series" | "studio" | "label" | "director" | "tag";
export type LibraryTagGroup = "theme" | "character" | "costume" | "body" | "act" | "play" | "kind" | "medium";
export interface LibraryRoot { rootId: string; contentKind: "jav"; addedAtMs: number }
export interface LibraryWork { folderId: string; rootId: string; state: LibraryWorkState; visible: boolean; code: string | null; manualCode: string | null; title: string | null; folderName?: string | null; releaseDate: string | null; discoveredAtMs: number; hasSubtitle: boolean; subtitleCount: number }
export interface LibraryFacetFilter { query: string; actorIds: number[]; tagIds: number[]; directorIds: number[]; seriesId: number | null; studioId: number | null; labelId: number | null; state: "unscraped" | "failed" | null; subtitle: boolean | null }
export type LibrarySort = "added" | "releaseDate" | "code" | "title";
export type LibraryEntitySort = "count" | "name";
/** L09: the backend counts only the first page; later pages carry null. */
export interface LibraryWorkPage { works: LibraryWork[]; nextCursor: string | null; total: number | null }
export interface LibraryFacetValue { entityId: number; name: string; count: number; avatarEntryId: string | null; group?: LibraryTagGroup | null }
export interface LibraryEntity {
  entityId: number;
  kind: LibraryEntityKind;
  name: string;
  group?: LibraryTagGroup | null;
  count: number;
  avatarEntryId: string | null;
  /** APH: the local photo row version; null when the actor has no stored photo. */
  photoAt?: number | null;
  recentFolderIds: string[];
}
/** L28: the backend counts only the first page; later pages carry null. */
export interface LibraryEntityPage { items: LibraryEntity[]; nextCursor: string | null; total: number | null; missingPhotos?: number | null }
export interface LibraryEntityRef { entityId: number; name: string; avatarEntryId: string | null; photoAt?: number | null }
export interface LibraryWorkDetail {
  folderId: string;
  code: string | null;
  manualCode: string | null;
  title: string | null;
  originalTitle: string | null;
  releaseDate: string | null;
  runtimeMin: number | null;
  rating: number | null;
  plot: string | null;
  source: string | null;
  state: LibraryWorkState;
  actors: LibraryEntityRef[];
  directors: LibraryEntityRef[];
  tags: LibraryEntityRef[];
  series: LibraryEntityRef | null;
  studio: LibraryEntityRef | null;
  label: LibraryEntityRef | null;
}
export interface LibraryTagCount { entityId: number; name: string; workCount: number }
export interface LibraryTagsEditResult { tags: LibraryTagCount[]; opIds: string[] }
export interface LibraryTagMerge { targetEntityId: number; targetName: string; targetWorkCount: number }
export interface LibraryTagRenameResult { mergeRequired: LibraryTagMerge | null; affectedWorks: number; opIds: string[] }
export interface LibraryTagDeleteResult { affectedWorks: number; opIds: string[] }
export interface ScrapeCandidate {
  candidateId: string;
  title: string;
  maker: string;
  releaseDate: string;
  runtimeMin: number | null;
  performers: string[];
  cover: "dmm_official_hd" | "dmm_probed" | "mgstage_official" | "official_site" | "jav_db_clean" | "no_official_cover" | "jav_db_marked" | "cover_unreachable";
  tags: number;
  actors: number;
  directors: number;
  fields: string[];
  removedActors?: string[];
}
export interface LibraryCandidatePicture { candidateId: string; url: string | null }
export interface LibraryCandidatePictures { pictures: LibraryCandidatePicture[] }
export interface LibraryWorkLength { minutes: number | null }
export type ScrapeSource = "dmm" | "jav_db" | "one_pondo" | "ten_musume" | "pacopacomama" | "carib" | "carib_pr" | "tokyo_hot" | "h4610" | "fc2" | "knights_visual" | "jav_library";
export type ScrapeOutcome =
  | { kind: "matched"; value: ScrapeCandidate }
  | { kind: "ambiguous"; value: ScrapeCandidate[] }
  | { kind: "not_found" }
  | { kind: "failed"; value: string };
export interface ScrapeDetail {
  title: string;
  code: string;
  performers: string[];
  releaseDate: string;
}
export type ScrapeStage = "metadata" | "cover";
export interface ScrapeStageEvent {
  sessionId: string;
  jobId: string;
  folderId: string;
  attempt?: number;
  stage: ScrapeStage;
  detail?: ScrapeDetail | null;
}
export interface ScrapeProgress {
  sessionId: string;
  jobId: string;
  folderId: string;
  attempt?: number;
  outcome: ScrapeOutcome;
  /** LC-60: the site that turned the lookup down. */
  refusedBy?: ScrapeSource | null;
  retryAfterMs?: number | null;
}
export type ScrapeEvent = ScrapeProgress | ScrapeStageEvent;
export function isScrapeStageEvent(event: ScrapeEvent): event is ScrapeStageEvent {
  return "stage" in event && event.stage !== undefined;
}
export interface ScrapeStatus {
  jobId: string;
  total: number;
  done: number;
  matched: number;
  waiting: number;
}
export interface ScrapeResultsPage {
  rows: ScrapeProgress[];
  nextCursor: string | null;
}
export interface LibraryWriteOp {
  opId: string;
  folderId: string;
  step: "organize" | "upload" | "replace" | "rename" | "commit" | "done" | "failed";
  error: string | null;
}
export type WriteProgress = LibraryWriteOp & { sessionId: string; jobId: string };
/** SCRX R14: the background subtitle job state of one work folder. */
export interface LibrarySubtitleStatus {
  folderId: string;
  state: "pending" | "running" | "done" | "none" | "failed";
  source: string | null;
  lang: string | null;
  error: string | null;
}
export interface LibrarySubtitleChanged {
  sessionId: string;
  status: LibrarySubtitleStatus;
}
export type LibraryActorPhotoState = "running" | "done" | "stopped" | "failed";
export interface LibraryActorPhotoChange { entityId: number; photoAt: number }
export interface LibraryActorPhotoProgress {
  sessionId: string;
  jobId: string;
  done: number;
  total: number;
  found: number;
  later: number;
  remaining: number;
  javdbClosed: boolean;
  state: LibraryActorPhotoState;
  changed: LibraryActorPhotoChange[];
}
export interface LibraryActorPhotoStartResult { jobId: string; total: number }
export interface LibraryActorPhotoUrl { entityId: number; url: string }
type Session = { expectedSessionId: string };
type Job = Session & { jobId: string };
export type ScrapePlacement = "front" | "back";
export interface LibraryScrapePort {
  scrapePreview(input: Session & { requestId: string; folderIds: string[]; placement: ScrapePlacement }): Promise<{ jobId: string }>;
  scrapeStatus(input: Session & { jobId?: string | null }): Promise<ScrapeStatus>;
  scrapeResults(input: Job & { cursor?: string | null; limit: number }): Promise<ScrapeResultsPage>;
  scrapeRetry(input: Job & { folderIds: string[] }): Promise<void>;
  scrapeChoose(input: Job & { folderId: string; candidateId: string }): Promise<void>;
  scrapeCancel(input: Job): Promise<void>;
  scrapeCommit(input: Job & { folderIds: string[]; overwriteCover: boolean; withSubtitles: boolean }): Promise<{ opIds: string[] }>;
  /** SCRX R15: queue one or more works for the background subtitle worker. */
  subtitleEnqueue(input: Session & { folderIds: string[] }): Promise<void>;
  /** SCRX R14: read the per-folder subtitle job state. */
  subtitleStatus(input: Session & { folderIds: string[] }): Promise<LibrarySubtitleStatus[]>;
  /** LC-96: every stored state change of a subtitle job. */
  onSubtitleChanged(handler: (event: LibrarySubtitleChanged) => void): () => void;
  writeOpsList(input: Session): Promise<LibraryWriteOp[]>;
  writeRetry(input: Session & { opId: string }): Promise<void>;
  writeDiscard(input: Session & { opId: string }): Promise<void>;
  onScrapeProgress(handler: (event: ScrapeEvent) => void): Promise<() => void>;
  onWriteProgress(handler: (event: WriteProgress) => void): Promise<() => void>;
}

/** LIB-B34..B47: organizing cloud folders by number. Wire codes stay strings;
 *  the locale file owns a text for every code and a general fallback. */
export type OrganizeDecision = "pair" | "own_folder" | "move_only" | "left_out";
export type OrganizeEntryKind = "unit" | "video" | "picture" | "subtitle";
export interface OrganizeKey { family: string; number: string }
export interface OrganizeEntry { entryId: string; parentId: string; name: string; kind: OrganizeEntryKind; sizeBytes?: number | null }
export interface OrganizeMismatch { unitName: string; looseName: string; better?: OrganizeKey | null }
export interface OrganizeRow {
  rowId: string;
  key: OrganizeKey;
  decision: OrganizeDecision;
  reason?: string | null;
  ticked: boolean;
  shape?: OrganizeDecision | null;
  unitId?: string | null;
  targetFolderName?: string | null;
  entries: OrganizeEntry[];
  mismatch?: OrganizeMismatch | null;
}
export interface OrganizeNotice { folderId: string; name: string; reason: string }
export interface OrganizeMetadataNote { folderId: string; name: string }
export interface OrganizePlan {
  planId: string;
  destinationId: string;
  allTogether: boolean;
  total: number;
  ready: number;
  leftOut: number;
  rows: OrganizeRow[];
  nextCursor: string | null;
  notices: OrganizeNotice[];
  metadataKept: OrganizeMetadataNote[];
}
export interface OrganizePlanPage { rows: OrganizeRow[]; nextCursor: string | null }
/** LIB-B54: the largest plan page the service allows; the page and the preview share it. */
export const ORGANIZE_PLAN_PAGE_LIMIT = 200;
export type OrganizeRunStatus = "planned" | "running" | "stopped" | "done" | "failed" | "undoing" | "undone";
export interface OrganizeRun {
  runId: string;
  planId: string;
  status: OrganizeRunStatus;
  destinationId: string;
  allTogether: boolean;
  createdAt: number;
  startedAt: number;
  updatedAt: number;
  finishedAt?: number | null;
  errorCode?: string | null;
  /** LIB-B45: when a rate-limited run or undo goes on again (ms epoch). */
  resumeAt?: number | null;
}
/** LIB-B52: every count of a run counts groups (numbers), never files. */
export interface OrganizeCounts { total: number; done: number; moved: number; skipped: number; failed: number }
export type OrganizeIssueOutcome = "failed" | "skipped";
/** LIB-B53: one group that did not end as moved, named by its number. */
export interface OrganizeIssue { groupKey: string; name: string; outcome: OrganizeIssueOutcome; reason: string }
export interface OrganizeUndoLeft { entryId: string; name: string; reason: string }
export interface OrganizeUndoResult { restored: number; trashedFolders: number; left: OrganizeUndoLeft[]; leftTotal: number }
/** LIB-B53: a small status without the journal; the lists are capped at 200. */
export interface OrganizeStatus {
  seq: number;
  run: OrganizeRun | null;
  counts: OrganizeCounts;
  currentName: string | null;
  canUndo: boolean;
  issues: OrganizeIssue[];
  issuesTotal: number;
  undo: OrganizeUndoResult;
}
export interface OrganizeProgress {
  sessionId: string;
  runId: string;
  seq: number;
  status: OrganizeRunStatus;
  total: number;
  done: number;
  moved: number;
  skipped: number;
  failed: number;
  errorCode?: string | null;
}

export interface LibraryOrganizePort {
  organizePlan(input: Session & { folderIds: string[]; destinationId: string; allTogether: boolean }): Promise<OrganizePlan>;
  organizePlanPage(input: Session & { planId: string; cursor?: string | null; limit: number }): Promise<OrganizePlanPage>;
  organizeStart(input: Session & { planId: string; selectedRowIds?: string[] | null }): Promise<{ runId: string }>;
  organizeStatus(input: Session): Promise<OrganizeStatus>;
  organizeStop(input: Session & { runId?: string | null }): Promise<void>;
  organizeResume(input: Session): Promise<{ runId: string }>;
  organizeUndo(input: Session): Promise<{ runId: string }>;
  onOrganizeProgress(handler: (event: OrganizeProgress) => void): Promise<() => void>;
}

export interface LibraryPort extends LibraryScrapePort, LibraryOrganizePort {
  candidatePictures(input: Job & { folderId: string }): Promise<LibraryCandidatePictures>;
  workLength(input: Session & { folderId: string }): Promise<LibraryWorkLength>;
  siteOpen(input: Session): Promise<{ passed: boolean }>;
  siteForget(input: Session): Promise<void>;
  siteState(input: Session): Promise<{ known: boolean; needed: boolean }>;
  rootsList(input: { expectedSessionId: string }): Promise<LibraryRoot[]>;
  rootsImport(input: { expectedSessionId: string; folderIds: string[]; contentKind: "jav" }): Promise<{ added: number; merged: number; alreadyIn: number }>;
  rootsMergeCount(input: { expectedSessionId: string; folderIds: string[] }): Promise<number>;
  rootRemove(input: { expectedSessionId: string; rootId: string }): Promise<void>;
  rootsContains(input: { expectedSessionId: string; entryIds: string[] }): Promise<string[]>;
  worksPage(input: { expectedSessionId: string; filter: LibraryFacetFilter; sort: LibrarySort; cursor?: string | null; limit: number }): Promise<LibraryWorkPage>;
  facets(input: { expectedSessionId: string; filter: LibraryFacetFilter; kind: string; query?: string; limit: number }): Promise<LibraryFacetValue[]>;
  entitiesPage(input: { expectedSessionId: string; kind: LibraryEntityKind; sort: LibraryEntitySort; cursor?: string | null; query?: string | null; limit?: number }): Promise<LibraryEntityPage>;
  workDetail(input: { expectedSessionId: string; folderId: string }): Promise<LibraryWorkDetail>;
  workDetails(input: { expectedSessionId: string; folderIds: string[] }): Promise<LibraryWorkDetail[]>;
  tagsEdit(input: { expectedSessionId: string; requestId: string; folderIds: string[]; add: string[]; remove: number[] }): Promise<LibraryTagsEditResult>;
  tagRename(input: { expectedSessionId: string; entityId: number; name: string; confirmMerge: boolean }): Promise<LibraryTagRenameResult>;
  tagDelete(input: { expectedSessionId: string; entityId: number }): Promise<LibraryTagDeleteResult>;
  syncNow(input: { expectedSessionId: string }): Promise<void>;
  onLibraryChanged(handler: (event: LibraryChanged) => void): Promise<() => void>;
  setManualCode(input: { expectedSessionId: string; folderId: string; code: string | null }): Promise<void>;
  actorPhotosStart(input: Session & { requestId: string }): Promise<LibraryActorPhotoStartResult>;
  actorPhotosCancel(input: Job): Promise<void>;
  actorPhotoUrls(input: Session & { entityIds: number[] }): Promise<LibraryActorPhotoUrl[]>;
  onActorPhotosProgress(handler: (event: LibraryActorPhotoProgress) => void): Promise<() => void>;
}

export interface LibraryChanged { sessionId: string | null; outcome: "ok" | "failed"; discovered: number; added: number; rowsWritten: number }

export type LibraryImportState = "idle" | "indexing" | "failed";
export interface LibraryImportSnapshot { state: LibraryImportState; revision: number; event: LibraryChanged | null; imported: boolean }
export const LIBRARY_ROOTS_CHANGED = "mypikpak:library-roots-changed";
export const LIBRARY_ROOTS_OPTIMISTIC = "mypikpak:library-roots-optimistic";
export const LIBRARY_IMPORT_FAILED = "mypikpak:library-import-failed";

export function foldLibraryName(value: string): string {
  return value.normalize("NFKC").toLocaleLowerCase().replace(/\s+/g, "");
}

/** LIB-B06: clicking an entity prefilters the works wall by that dimension. */
export function entityFilter(kind: LibraryEntityKind, entityId: number): Partial<LibraryFacetFilter> {
  switch (kind) {
    case "actor": return { actorIds: [entityId] };
    case "tag": return { tagIds: [entityId] };
    case "director": return { directorIds: [entityId] };
    case "series": return { seriesId: entityId };
    case "studio": return { studioId: entityId };
    case "label": return { labelId: entityId };
    default: return {};
  }
}

export function applyEntityToFilter(filter: LibraryFacetFilter, kind: LibraryEntityKind, entityId: number): LibraryFacetFilter {
  return { ...filter, ...entityFilter(kind, entityId) };
}

/** LUR2-4/R6: the segment an entity page highlights; 导演 has no segment and
 *  keeps the segment the user came from. */
export type LibraryEntitySegment = "actors" | "series" | "studios" | "tags";
export function entitySegment(kind: LibraryEntityKind): LibraryEntitySegment | null {
  switch (kind) {
    case "actor": return "actors";
    case "series": return "series";
    case "studio":
    case "label": return "studios";
    case "tag": return "tags";
    case "director": return null;
    default: return null;
  }
}

export function entityInFilter(filter: LibraryFacetFilter, entity: Pick<LibraryEntity, "kind" | "entityId">): boolean {
  switch (entity.kind) {
    case "actor": return filter.actorIds.includes(entity.entityId);
    case "tag": return filter.tagIds.includes(entity.entityId);
    case "director": return filter.directorIds.includes(entity.entityId);
    case "series": return filter.seriesId === entity.entityId;
    case "studio": return filter.studioId === entity.entityId;
    case "label": return filter.labelId === entity.entityId;
    default: return false;
  }
}
