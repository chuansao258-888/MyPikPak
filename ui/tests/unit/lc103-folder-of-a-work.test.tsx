// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { openDriveEntry, type OpenDriveEntryDeps } from "../../src/app/openDriveEntry";
import type { CollectionWorksPort, WorkDetail, WorkSummary } from "../../src/domain/collectionWorks";
import type { DriveEntry } from "../../src/domain/drive";
import type { DriveEntryDetail } from "../../src/features/files";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { flush } from "./support/libraryPage";

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const entry = (id: string, name: string, kind: DriveEntry["kind"], category: DriveEntry["category"]): DriveEntry =>
  ({ id, name, kind, category, sizeBytes: 1, modifiedAt: null, starred: false });

const folder = entry("film", "示例作品", "folder", "folder");
const still = entry("film-still", "剧照.jpg", "file", "image");
const detail: WorkDetail = {
  folderId: "film", coverage: "complete", cover: null, totalSizeBytes: 2,
  videos: [{ entry: entry("film-video", "work.mp4", "file", "video"), subtitleEntryIds: [], history: null }],
  stills: [still], subfolders: [], others: [], alsoIn: [],
};
const summary: WorkSummary = {
  folderId: "film", coverage: "complete", isWork: true, videoCount: 1, imageCount: 1, subtitleCount: 0,
  countsTruncated: false, cover: null, firstVideoId: "film-video", resume: null,
};

async function openWorkOfCollection() {
  const { port } = createSyntheticCollections(() => "account", (_account, id) => id === folder.id ? folder : null);
  const collection = await port.create({ expectedSessionId: "session", name: "片单" });
  await port.setMemberships({
    expectedSessionId: "session", entryIds: [folder.id], addCollectionIds: [collection.collectionId], removeCollectionIds: [],
  });
  const worksPort = {
    workSummaries: vi.fn(async () => [summary]), workDetail: vi.fn(async () => detail), setWorkCover: vi.fn(),
  } satisfies CollectionWorksPort;
  const drive = { listDirectory: vi.fn(async () => ({ items: [folder], nextCursor: null })) };
  const open = vi.fn();
  const reveal = vi.fn();
  render(<CollectionsPage port={port} sessionId="session" drivePort={drive} worksPort={worksPort}
    onOpenEntry={open} onRevealEntry={reveal} onPublishFeedback={vi.fn()} />);
  await flush();
  fireEvent.click(within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "片单" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: /示例作品/ }));
  await waitFor(() => expect(document.querySelector('[data-work-thumbnail="film-still"]')).toBeInTheDocument());
  return { open, reveal };
}

it("lc103_the_work_of_a_collection_opens_its_own_folder", async () => {
  const { open, reveal } = await openWorkOfCollection();
  fireEvent.click(document.querySelector<HTMLElement>(".mp-work-page")!.querySelector('button[aria-label="更多"]')!);
  fireEvent.click(await screen.findByRole("menuitem", { name: "打开所在文件夹" }));
  expect(open).toHaveBeenCalledWith(expect.objectContaining({ id: "film", kind: "folder" }));
  expect(reveal).not.toHaveBeenCalled();
});

it("lc103_a_still_of_the_work_is_shown_in_the_folder_that_holds_it", async () => {
  const { open, reveal } = await openWorkOfCollection();
  fireEvent.contextMenu(document.querySelector('[data-work-thumbnail="film-still"]')!);
  fireEvent.click(await screen.findByRole("menuitem", { name: "打开所在文件夹" }));
  expect(reveal).toHaveBeenCalledWith(still);
  expect(open).not.toHaveBeenCalled();
});

it("lc103_the_page_that_opens_is_the_folder_itself_without_a_selection", async () => {
  const setFilesNavigate = vi.fn();
  const openFilesPage = vi.fn();
  const deps: OpenDriveEntryDeps = {
    sessionId: "session",
    getEntry: async () => ({ ...folder, locationPath: [{ id: "root-1", name: "影片" }] }) as unknown as DriveEntryDetail,
    activeSessionIdRef: { current: "session" }, canPlayMedia: true, openMediaEntry: vi.fn(), setFilesNavigate,
    clearFilesSearchOrigin: vi.fn(), openFilesPage, navSeqRef: { current: 0 },
  };
  openDriveEntry(deps, folder);
  await waitFor(() => expect(openFilesPage).toHaveBeenCalledOnce());
  const request = setFilesNavigate.mock.calls[0]![0];
  expect(request.path).toEqual([{ id: "root-1", name: "影片" }, { id: "film", name: "示例作品" }]);
  expect(request.selectEntryId).toBeUndefined();
});
