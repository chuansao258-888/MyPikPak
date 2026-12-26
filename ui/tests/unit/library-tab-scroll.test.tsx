// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LibraryPage } from "../../src/features/library/LibraryPage";
import { syntheticScrape } from "../../preview/scenarios/libraryScrape";
import { syntheticOrganize } from "../../preview/scenarios/libraryOrganize";
import type {
  LibraryEntity, LibraryImportSnapshot, LibraryPort, LibraryWork, LibraryWorkDetail,
} from "../../src/domain/library";
import type { DriveEntry } from "../../src/domain/drive";

const SESSION = "session-scroll";
const ACCOUNT = "account-scroll";
const IDLE: LibraryImportSnapshot = { state: "idle", revision: 0, event: null, imported: false };

const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true,
  code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`, releaseDate: null,
  discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
});

const actor: LibraryEntity = {
  entityId: 101, kind: "actor", name: "演员甲", count: 1, avatarEntryId: null, recentFolderIds: [],
};

const detail = (folderId: string): LibraryWorkDetail => ({
  folderId, code: `ABP-${folderId}`, manualCode: null, title: `作品 ${folderId}`, originalTitle: null,
  releaseDate: null, runtimeMin: null, rating: null, plot: null, source: "dmm", state: "scraped",
  actors: [], directors: [], tags: [], series: null, studio: null, label: null,
});

function makePort(works: LibraryWork[]): LibraryPort {
  return {
    ...syntheticScrape(() => works, (session) => session),
    ...syntheticOrganize((session) => session),
    rootsList: vi.fn(async () => [{ rootId: "root", contentKind: "jav" as const, addedAtMs: 1 }]),
    rootsImport: vi.fn(async () => ({ added: 1, merged: 0, alreadyIn: 0 })),
    rootsMergeCount: vi.fn(async () => 0),
    rootRemove: vi.fn(async () => undefined),
    rootsContains: vi.fn(async () => [] as string[]),
    worksPage: vi.fn(async () => ({ works, nextCursor: null, total: works.length })),
    facets: vi.fn(async () => []),
    entitiesPage: vi.fn(async ({ kind }: { kind: string }) => (
      kind === "actor" ? { items: [actor], nextCursor: null, total: 1 } : { items: [], nextCursor: null, total: 0 }
    )),
    workDetail: vi.fn(async ({ folderId }: { folderId: string }) => detail(folderId)),
    workDetails: vi.fn(async () => []),
    tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })),
    tagRename: vi.fn(async () => ({ mergeRequired: null, affectedWorks: 0, opIds: [] })),
    tagDelete: vi.fn(async () => ({ affectedWorks: 0, opIds: [] })),
    syncNow: vi.fn(async () => undefined),
    onLibraryChanged: vi.fn(async () => () => undefined),
    setManualCode: vi.fn(async () => undefined),
  } as unknown as LibraryPort;
}

const drivePort = {
  listDirectory: vi.fn(async () => ({ items: [] as DriveEntry[], nextCursor: null })),
};

const libraryPage = (port: LibraryPort) => (
  <LibraryPage
    libraryPort={port}
    drivePort={drivePort as never}
    sessionId={SESSION}
    accountKey={ACCOUNT}
    collectionsContent={() => null}
    onPublishFeedback={vi.fn()}
    importFolders={vi.fn(async () => undefined)}
    importStatus={IDLE}
    onImportStateChange={vi.fn()}
  />
);

function stubScroll(panel: HTMLElement) {
  let top = 0;
  Object.defineProperty(panel, "scrollTop", {
    configurable: true,
    get: () => top,
    set: (value: number) => { top = value; },
  });
  return {
    scrollTo(value: number) {
      top = value;
      fireEvent.scroll(panel);
    },
  };
}

beforeEach(() => localStorage.clear());
afterEach(cleanup);

describe("FB-08 library per-tab scroll restore", () => {
  it("restores each tab's scroll position and restores the wall after drill-in", async () => {
    const works = [work("1"), work("2")];
    const port = makePort(works);
    const view = render(libraryPage(port));
    await waitFor(() => expect(view.container.querySelector(".mp-work-poster-wall")).toBeTruthy());
    const panel = screen.getByTestId("library-content-panel");
    const scroller = stubScroll(panel);

    const clickSegment = (name: string) => {
      const segmented = view.container.querySelector<HTMLElement>(".mp-library-sticky .mp-segmented")!;
      fireEvent.click(within(segmented).getByRole("button", { name }));
    };
    scroller.scrollTo(420);
    // Switch tab: the works position is remembered; actors starts at the top.
    clickSegment("演员");
    await waitFor(() => expect(panel.scrollTop).toBe(0));
    await waitFor(() => expect(view.container.querySelector(".mp-lib-actor-grid")).toBeTruthy());
    scroller.scrollTo(180);

    clickSegment("作品");
    await waitFor(() => expect(view.container.querySelector(".mp-work-poster-wall")).toBeTruthy());
    expect(panel.scrollTop).toBe(420);

    clickSegment("演员");
    await waitFor(() => expect(view.container.querySelector(".mp-lib-actor-grid")).toBeTruthy());
    expect(panel.scrollTop).toBe(180);

    clickSegment("作品");
    await waitFor(() => expect(view.container.querySelector(".mp-work-poster-wall")).toBeTruthy());
    expect(panel.scrollTop).toBe(420);

    // LC-20: sorting the current wall starts the new query at the top.
    scroller.scrollTo(3000);
    fireEvent.click(view.container.querySelector<HTMLButtonElement>(".mp-library-facets .mp-sort-trigger, .mp-library-facets .mp-sort-icon")!);
    fireEvent.click(screen.getByRole("menuitemradio", { name: "番号" }));
    expect(panel.scrollTop).toBe(0);

    // Drill into a work page: the tab scroll is saved; returning restores it.
    const card = view.container.querySelector<HTMLElement>(".mp-work-poster-card")!;
    scroller.scrollTo(333);
    fireEvent.doubleClick(card);
    await waitFor(() => expect(view.container.querySelector(".mp-work-route-bar, .mp-work-heading")).toBeTruthy());
    const crumb = screen.getByRole("navigation", { name: "面包屑" });
    fireEvent.click(crumb.querySelector("button")!);
    await waitFor(() => expect(view.container.querySelector(".mp-work-poster-wall")).toBeTruthy());
    expect(panel.scrollTop).toBe(333);
  });
});

it("ui76_the_header_stands_outside_the_scroller_and_belongs_to_the_page_menu", async () => {
  const view = render(<div className="mp-main-col">{libraryPage(makePort([work("1")]))}</div>);
  await waitFor(() => expect(view.container.querySelector(".mp-work-poster-wall")).toBeTruthy());
  const page = view.container.querySelector<HTMLElement>(".mp-library-page")!;
  const header = page.querySelector<HTMLElement>(".mp-sticky-page-header")!;
  const scroller = page.querySelector<HTMLElement>(".mp-library-panel")!;
  expect(scroller).not.toBe(page);
  expect(header.compareDocumentPosition(scroller)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  expect(header.querySelector(".mp-library-facets")).toBeTruthy();
  expect(scroller.querySelector(".mp-work-poster-wall")).toBeTruthy();
  fireEvent.contextMenu(header);
  expect(await screen.findByRole("menu", { name: "影库空白处操作" })).toBeVisible();
});
