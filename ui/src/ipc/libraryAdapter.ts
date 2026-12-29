import { callIpc } from "./client";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { commands } from "./commands";
import {
  type LibraryActorPhotoProgressDto,
  type LibraryChangedDto,
  type LibraryOrganizeProgressDto_Serialize,
  type LibraryOrganizeRowDto_Serialize,
  type LibraryOrganizeRunDto_Serialize,
  type LibraryScrapeProgressDto_Serialize,
  type LibraryScrapeStageEventDto_Serialize,
  type LibrarySubtitleChangedDto,
  type LibraryWriteProgressDto_Serialize,
} from "./generated/bindings";
import type { LibraryActorPhotoProgress, LibraryChanged, LibraryEntityKind, LibraryPort, LibrarySubtitleStatus, LibraryWork, OrganizeDecision, OrganizeEntryKind, OrganizeIssueOutcome, OrganizeProgress, OrganizeRow, OrganizeRun, OrganizeRunStatus } from "../domain/library";

const STATE_BY_WIRE: Record<string, LibraryWork["state"]> = {
  unscraped: "unscraped",
  nocode: "noCode",
  scraped: "scraped",
  nfo: "nfo",
  nfoinvalid: "nfoInvalid",
  failed: "failed",
  missing: "missing",
  outside: "outside",
};

function parseState(state: string): LibraryWork["state"] {
  return STATE_BY_WIRE[state] ?? "unscraped";
}

function organizeRow(row: LibraryOrganizeRowDto_Serialize): OrganizeRow {
  return {
    ...row,
    decision: row.decision as OrganizeDecision,
    shape: row.shape as OrganizeDecision | null,
    entries: row.entries.map((entry) => ({ ...entry, kind: entry.kind as OrganizeEntryKind })),
  };
}

function organizeRun(run: LibraryOrganizeRunDto_Serialize): OrganizeRun {
  return { ...run, status: run.status as OrganizeRunStatus };
}

export function createLibraryAdapter(): { libraryPort: LibraryPort } {
  const libraryPort: LibraryPort = {
    scrapePreview: (input) => callIpc("library_scrape_preview", () => commands.libraryScrapePreview(input)),
    scrapeStatus: (input) => callIpc("library_scrape_status", () => commands.libraryScrapeStatus({
      expectedSessionId: input.expectedSessionId,
      jobId: input.jobId ?? null,
    })),
    scrapeResults: (input) => callIpc("library_scrape_results", () => commands.libraryScrapeResults({
      expectedSessionId: input.expectedSessionId,
      jobId: input.jobId,
      cursor: input.cursor ?? null,
      limit: input.limit,
    })),
    scrapeRetry: (input) => callIpc("library_scrape_retry", () => commands.libraryScrapeRetry(input)).then(() => undefined),
    scrapeChoose: (input) => callIpc("library_scrape_choose", () => commands.libraryScrapeChoose(input)).then(() => undefined),
    candidatePictures: (input) => callIpc("library_candidate_pictures", () => commands.libraryCandidatePictures(input)),
    workLength: (input) => callIpc("library_work_length", () => commands.libraryWorkLength(input)),
    scrapeCancel: (input) => callIpc("library_scrape_cancel", () => commands.libraryScrapeCancel(input)).then(() => undefined),
    scrapeCommit: (input) => callIpc("library_scrape_commit", () => commands.libraryScrapeCommit(input)),
    subtitleEnqueue: (input) => callIpc("library_subtitle_enqueue", () => commands.librarySubtitleEnqueue(input)).then(() => undefined),
    subtitleStatus: (input) => callIpc("library_subtitle_status", () => commands.librarySubtitleStatus(input))
      .then((list) => list.map((item) => ({ ...item, state: item.state as LibrarySubtitleStatus["state"] }))),
    onSubtitleChanged: (handler) => {
      let stopped = false;
      const listener = getCurrentWebviewWindow().listen<LibrarySubtitleChangedDto>(
        "library://subtitle-changed",
        ({ payload }) => {
          if (stopped) return;
          handler({
            sessionId: payload.sessionId,
            status: {
              ...payload.status,
              state: payload.status.state as LibrarySubtitleStatus["state"],
              source: payload.status.source ?? null,
              lang: payload.status.lang ?? null,
              error: payload.status.error ?? null,
            },
          });
        },
      );
      void listener.catch(() => undefined);
      return () => {
        stopped = true;
        void listener.then((stop) => stop(), () => undefined);
      };
    },
    writeOpsList: (input) => callIpc("library_write_ops_list", () => commands.libraryWriteOpsList(input)),
    writeRetry: (input) => callIpc("library_write_retry", () => commands.libraryWriteRetry(input)).then(() => undefined),
    writeDiscard: (input) => callIpc("library_write_discard", () => commands.libraryWriteDiscard(input)).then(() => undefined),
    onScrapeProgress: (handler) => {
      const progress = getCurrentWebviewWindow().listen<LibraryScrapeProgressDto_Serialize>(
        "library://scrape-progress", ({ payload }) => handler(payload),
      );
      const stage = getCurrentWebviewWindow().listen<LibraryScrapeStageEventDto_Serialize>(
        "library://scrape-stage", ({ payload }) => handler(payload),
      );
      return Promise.all([progress, stage]).then(([offProgress, offStage]) => () => {
        offProgress();
        offStage();
      });
    },
    onWriteProgress: (handler) => getCurrentWebviewWindow().listen<LibraryWriteProgressDto_Serialize>(
      "library://write-progress", ({ payload }) => handler(payload),
    ),
    onLibraryChanged: (handler) => getCurrentWebviewWindow().listen<LibraryChangedDto>(
      "library://changed", ({ payload }) => handler(payload as LibraryChanged),
    ),
    actorPhotosStart: (input) => callIpc("library_actor_photos_start", () => commands.libraryActorPhotosStart(input)),
    actorPhotosCancel: (input) => callIpc("library_actor_photos_cancel", () => commands.libraryActorPhotosCancel(input)).then(() => undefined),
    actorPhotoUrls: (input) => callIpc("library_actor_photo_urls", () => commands.libraryActorPhotoUrls(input)),
    onActorPhotosProgress: (handler) => getCurrentWebviewWindow().listen<LibraryActorPhotoProgressDto>(
      "library://actor-photos-progress", ({ payload }) => handler(payload as LibraryActorPhotoProgress),
    ),
    rootsList: (input) =>
      callIpc("library_roots_list", () => commands.libraryRootsList(input)).then((roots) =>
        roots.map((root) => ({ ...root, contentKind: "jav" as const })),
      ),
    rootsImport: (input) => callIpc("library_roots_import", () => commands.libraryRootsImport(input)),
    rootsMergeCount: (input) => callIpc("library_roots_merge_count", () => commands.libraryRootsMergeCount(input)),
    rootRemove: (input) => callIpc("library_root_remove", () => commands.libraryRootRemove(input)).then(() => undefined),
    rootsContains: (input) => callIpc("library_roots_contains", () => commands.libraryRootsContains(input)),
    worksPage: (input) =>
      callIpc("library_works_page", () => commands.libraryWorksPage(input)).then((page) => ({
        ...page,
        works: page.works.map((work) => ({ ...work, state: parseState(work.state) })),
      })),
    facets: (input) => callIpc("library_facets", () => commands.libraryFacets(input)),
    entitiesPage: (input) => callIpc("library_entities_page", () => commands.libraryEntitiesPage({ ...input, cursor: input.cursor ?? null, limit: input.limit ?? 200 }))
      .then((page) => ({ ...page, items: page.items.map((item) => ({ ...item, kind: item.kind as LibraryEntityKind })) })),
    workDetail: (input) => callIpc("library_work_detail", () => commands.libraryWorkDetail(input)).then((detail) => ({ ...detail, state: parseState(detail.state) })),
    workDetails: (input) => callIpc("library_work_details", () => commands.libraryWorkDetails(input))
      .then((details) => details.map((detail) => ({ ...detail, state: parseState(detail.state) }))),
    tagsEdit: (input) => callIpc("library_tags_edit", () => commands.libraryTagsEdit(input)),
    tagRename: (input) => callIpc("library_tag_rename", () => commands.libraryTagRename(input)),
    tagDelete: (input) => callIpc("library_tag_delete", () => commands.libraryTagDelete(input)),
    organizePlan: (input) => callIpc("library_organize_plan", () => commands.libraryOrganizePlan(input))
      .then((plan) => ({ ...plan, rows: plan.rows.map(organizeRow) })),
    organizePlanPage: (input) => callIpc("library_organize_plan_page", () => commands.libraryOrganizePlanPage({
      expectedSessionId: input.expectedSessionId,
      planId: input.planId,
      cursor: input.cursor ?? null,
      limit: input.limit,
    })).then((page) => ({ ...page, rows: page.rows.map(organizeRow) })),
    organizeStart: (input) => callIpc("library_organize_start", () => commands.libraryOrganizeStart({
      expectedSessionId: input.expectedSessionId,
      planId: input.planId,
      selectedRowIds: input.selectedRowIds ?? null,
    })),
    organizeStatus: (input) => callIpc("library_organize_status", () => commands.libraryOrganizeStatus(input))
      .then((status) => ({
        ...status,
        run: status.run ? organizeRun(status.run) : null,
        issues: status.issues.map((issue) => ({ ...issue, outcome: issue.outcome as OrganizeIssueOutcome })),
      })),
    organizeStop: (input) => callIpc("library_organize_stop", () => commands.libraryOrganizeStop({
      expectedSessionId: input.expectedSessionId,
      runId: input.runId ?? null,
    })).then(() => undefined),
    organizeResume: (input) => callIpc("library_organize_resume", () => commands.libraryOrganizeResume(input)),
    organizeUndo: (input) => callIpc("library_organize_undo", () => commands.libraryOrganizeUndo(input)),
    onOrganizeProgress: (handler) => getCurrentWebviewWindow().listen<LibraryOrganizeProgressDto_Serialize>(
      "library://organize-progress", ({ payload }) => handler({ ...payload, status: payload.status as OrganizeRunStatus } as OrganizeProgress),
    ),
    syncNow: (input) => callIpc("library_sync_now", () => commands.librarySyncNow(input)).then(() => undefined),
    setManualCode: (input) => callIpc("library_set_manual_code", () => commands.librarySetManualCode(input)).then(() => undefined),
    siteOpen: (input) => callIpc("library_site_open", () => commands.librarySiteOpen(input)),
    siteForget: (input) => callIpc("library_site_forget", () => commands.librarySiteForget(input)).then(() => undefined),
    siteState: (input) => callIpc("library_site_state", () => commands.librarySiteState(input)),
  };
  return { libraryPort };
}
