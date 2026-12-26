import { act, fireEvent, render, screen, within } from "@testing-library/react";
import type { ComponentProps } from "react";
import { vi } from "vitest";
import { syntheticScrape } from "../../../preview/scenarios/libraryScrape";
import { syntheticOrganize } from "../../../preview/scenarios/libraryOrganize";
import { LibraryPage } from "./scrapeJob";
import type { CollectionWorksPort } from "../../../src/domain/collectionWorks";
import type { DriveEntry } from "../../../src/domain/drive";
import type { LibraryEntity, LibraryEntityRef, LibraryPort, LibraryWork, LibraryWorkDetail } from "../../../src/domain/library";

export const libraryWork = (id: string, extra: Partial<LibraryWork> = {}): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true, code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`,
  releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0, ...extra,
});

export const libraryEntity = (entityId: number, name: string, extra: Partial<LibraryEntity> = {}): LibraryEntity => ({
  entityId, kind: "actor", name, count: 1, avatarEntryId: null, recentFolderIds: [], ...extra,
});

export const libraryDetail = (folderId: string, actors: LibraryEntityRef[]): LibraryWorkDetail => ({
  folderId, code: `ABP-${folderId}`, manualCode: null, title: `作品 ${folderId}`, originalTitle: null, releaseDate: null, runtimeMin: null,
  rating: null, plot: null, source: null, state: "scraped", actors, directors: [], tags: [], series: null, studio: null, label: null,
});

/** A library with one folder; a case replaces the calls it is about. */
export function mountLibrary(works: LibraryWork[], overrides: Partial<LibraryPort>, drive: Record<string, unknown> = {}, collectionWorks: Partial<CollectionWorksPort> = {}, props: Partial<ComponentProps<typeof LibraryPage>> = {}) {
  const port = {
    ...syntheticScrape(() => works, (session) => session),
    ...syntheticOrganize((session) => session),
    rootsList: vi.fn(async () => [{ rootId: "root", contentKind: "jav" as const, addedAtMs: 1 }]),
    worksPage: vi.fn(async () => ({ works, nextCursor: null, total: works.length })),
    facets: vi.fn(async () => []),
    entitiesPage: vi.fn(async () => ({ items: [], nextCursor: null, total: 0 })),
    workDetail: vi.fn(async ({ folderId }: { folderId: string }) => libraryDetail(folderId, [])),
    workDetails: vi.fn(async () => []),
    syncNow: vi.fn(async () => undefined),
    onLibraryChanged: vi.fn(async () => () => undefined),
    actorPhotosStart: vi.fn(async () => ({ jobId: "job", total: 0 })),
    actorPhotosCancel: vi.fn(async () => undefined),
    actorPhotoUrls: vi.fn(async () => []),
    onActorPhotosProgress: vi.fn(async () => () => undefined),
    ...overrides,
  } as unknown as LibraryPort;
  const drivePort = { listDirectory: vi.fn(async () => ({ items: [] as DriveEntry[], nextCursor: null })), ...drive };
  const worksPort: CollectionWorksPort = {
    workSummaries: async () => [],
    workDetail: async ({ folderId }) => ({ folderId, coverage: "complete", cover: null, totalSizeBytes: 0, videos: [], stills: [], subfolders: [], others: [], alsoIn: [] }),
    setWorkCover: async () => ({ cover: null }),
    ...collectionWorks,
  };
  return render(<LibraryPage libraryPort={port} drivePort={drivePort as never} worksPort={worksPort} sessionId="s" accountKey="account"
    collectionsContent={() => null} onPublishFeedback={vi.fn()} importFolders={vi.fn(async () => undefined)}
    importStatus={{ state: "idle", revision: 0, event: null, imported: false }} onImportStateChange={vi.fn()} {...props} />);
}

/** Lets every answer that is ready, and what follows from it, reach the page. */
export const flush = (ms = 0) => act(async () => { await new Promise((resolve) => { setTimeout(resolve, ms); }); });

export async function openSegment(name: string) {
  fireEvent.click(within(screen.getByRole("group", { name: "影库分段" })).getByRole("button", { name }));
  await flush();
}

export async function openWork(folderId: string) {
  fireEvent.doubleClick(document.querySelector(`.mp-work-poster-wall [data-work-id="${folderId}"] .mp-work-poster-title`)!);
  await flush();
}

export async function openActor(entityId: number) {
  fireEvent.doubleClick(document.querySelector(`.mp-lib-actor[data-entity-id="${entityId}"]`)!);
  await flush();
}
