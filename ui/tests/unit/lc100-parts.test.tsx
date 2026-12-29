// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useWorkspaceFeedback } from "../../src/app/hooks/useWorkspaceFeedback";
import type { CollectionWorksPort, WorkDetail, WorkSummary } from "../../src/domain/collectionWorks";
import type { DriveEntry, DrivePort } from "../../src/features/files";
import { FilesPage } from "../../src/features/files";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import type { WorkspacePlaybackPort } from "../../src/ipc/playbackAdapter";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { openWork, flush, libraryWork, mountLibrary } from "./support/libraryPage";

const folder: DriveEntry = {
  id: "work",
  name: "示例作品",
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: null,
  starred: false,
};
const video: DriveEntry = {
  id: "part-1",
  name: "[x]abc-476.mp4",
  kind: "file",
  category: "video",
  sizeBytes: 1000,
  modifiedAt: null,
  starred: false,
};
const summary: WorkSummary = {
  folderId: folder.id,
  coverage: "complete",
  isWork: true,
  videoCount: 1,
  imageCount: 0,
  subtitleCount: 0,
  countsTruncated: false,
  cover: null,
  firstVideoId: video.id,
  resume: null,
};
const detail: WorkDetail = {
  folderId: folder.id,
  coverage: "complete",
  cover: null,
  totalSizeBytes: 1000,
  videos: [{ entry: video, subtitleEntryIds: [], history: null }],
  stills: [],
  subfolders: [],
  others: [],
  alsoIn: [],
};

function worksPort(): CollectionWorksPort {
  return {
    workSummaries: vi.fn(async () => [summary]),
    workDetail: vi.fn(async () => detail),
    setWorkCover: vi.fn(async () => ({ cover: null })),
  };
}

async function clickWorkPagePlayButtons(onOpenMedia: ReturnType<typeof vi.fn>) {
  await waitFor(() => expect(screen.getByRole("button", { name: "播放" })).toBeVisible());
  const page = document.querySelector<HTMLElement>(".mp-work-page")!;
  fireEvent.click(within(page).getByRole("button", { name: "播放" }));
  fireEvent.click(within(page).getByRole("button", { name: `播放${video.name}` }));
  expect(onOpenMedia).toHaveBeenNthCalledWith(1, video, false, "parts");
  expect(onOpenMedia).toHaveBeenNthCalledWith(2, video, undefined, "parts");
}

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("LC-100 parts order", () => {
  it("lc100_work_pages_ask_for_the_order_of_the_parts", async () => {
    const libraryOpen = vi.fn();
    mountLibrary([libraryWork(folder.id)], {}, {}, worksPort(), {
      onOpenMedia: libraryOpen,
    });
    await flush();
    await flush();
    await openWork(folder.id);
    await clickWorkPagePlayButtons(libraryOpen);
    cleanup();

    const fake = createSyntheticCollections(
      () => "account",
      (_account, id) => (id === folder.id ? folder : null),
    );
    const collection = await fake.port.create({
      expectedSessionId: "s",
      name: "示例片单",
    });
    await fake.port.setMemberships({
      expectedSessionId: "s",
      entryIds: [folder.id],
      addCollectionIds: [collection.collectionId],
      removeCollectionIds: [],
    });
    const collectionOpen = vi.fn();
    render(
      <CollectionsPage
        port={fake.port}
        sessionId="s"
        drivePort={{}}
        worksPort={worksPort()}
        onOpenMedia={collectionOpen}
        onPublishFeedback={vi.fn()}
      />,
    );
    const tree = await screen.findByRole("tree", { name: "片单树" });
    fireEvent.click(within(tree).getByRole("button", { name: "示例片单" }));
    // The play button of the card starts the work as its page does.
    const card = await screen.findByRole("option", { name: /示例作品/ });
    fireEvent.click(await within(card).findByRole("button", { name: `播放${folder.name}` }));
    await waitFor(() => expect(collectionOpen).toHaveBeenCalledExactlyOnceWith(video, false, "parts"));
    collectionOpen.mockClear();
    fireEvent.doubleClick(card);
    await clickWorkPagePlayButtons(collectionOpen);
  });

  it("lc100_other_places_do_not", async () => {
    const filesOpen = vi.fn();
    render(
      <FilesPage
        sessionId="s"
        drivePort={{
          listDirectory: vi.fn(async () => ({ items: [video], nextCursor: null })),
        }}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        onOpenMedia={filesOpen}
      />,
    );
    fireEvent.doubleClick(await screen.findByRole("option", { name: /\[x\]abc-476\.mp4/ }));
    expect(filesOpen).toHaveBeenCalledExactlyOnceWith({
      id: video.id,
      name: video.name,
      category: video.category,
    });
    cleanup();

    const openMedia = vi.fn(async () => ({
      playbackId: "p-1",
      windowId: "viewer-1",
      generation: 1,
      entryId: video.id,
      state: "playing" as const,
      film: { items: [], currentIndex: 0, truncated: false },
      resumeFromMs: null,
    }));
    const workspacePlayback: WorkspacePlaybackPort = {
      openMedia,
      openDefaultApp: vi.fn(async () => ({ opened: true })),
      subscribeFeedback: vi.fn(() => () => undefined),
    };
    const { result } = renderHook(() =>
      useWorkspaceFeedback({
        sessionId: "s",
        activeSessionIdRef: { current: "s" },
        workspacePlayback,
        drivePort: {} as DrivePort,
        setActivePage: vi.fn(),
        onShare: vi.fn(),
        onDownload: vi.fn(),
        publishFeedback: vi.fn(),
        onSessionChanged: vi.fn(),
      }),
    );
    await act(async () => {
      await result.current.openMediaEntry(video.id, false, video.category);
    });
    expect(openMedia).toHaveBeenCalledExactlyOnceWith({
      entryId: video.id,
      expectedSessionId: "s",
    });
  });
});
