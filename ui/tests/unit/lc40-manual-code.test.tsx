// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LibraryPage } from "./support/scrapeJob";
import type {
  LibraryImportSnapshot, LibraryPort, LibraryWork, LibraryWorkDetail,
} from "../../src/domain/library";
import { syntheticScrape } from "../../preview/scenarios/libraryScrape";
import { syntheticOrganize } from "../../preview/scenarios/libraryOrganize";

const SESSION = "session-lc40";
const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true,
  code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`, releaseDate: null,
  discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
});
const detail = (folderId: string): LibraryWorkDetail => ({
  folderId, code: "ABP-w1", manualCode: null, title: "作品 w1", originalTitle: null,
  releaseDate: null, runtimeMin: null, rating: null, plot: "", source: "dmm", state: "scraped",
  actors: [], directors: [], tags: [], series: null, studio: null, label: null,
});
const IDLE: LibraryImportSnapshot = { state: "idle", revision: 0, event: null, imported: false };

function makePort(works: LibraryWork[], setManualCode: LibraryPort["setManualCode"]): LibraryPort {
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
    entitiesPage: vi.fn(async () => ({ items: [], nextCursor: null, total: 0 })),
    workDetail: vi.fn(async ({ folderId }: { folderId: string }) => detail(folderId)),
    workDetails: vi.fn(async () => []),
    tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })),
    tagRename: vi.fn(async () => ({ mergeRequired: null, affectedWorks: 0, opIds: [] })),
    tagDelete: vi.fn(async () => ({ affectedWorks: 0, opIds: [] })),
    syncNow: vi.fn(async () => undefined),
    onLibraryChanged: vi.fn(async () => () => undefined),
    setManualCode,
    actorPhotosStart: vi.fn(async () => ({ jobId: "photo-job", total: 0 })),
    actorPhotosCancel: vi.fn(async () => undefined),
    actorPhotoUrls: vi.fn(async () => []),
    onActorPhotosProgress: vi.fn(async () => () => undefined),
    candidatePictures: vi.fn(async () => ({ pictures: [] })),
    workLength: vi.fn(async () => ({ minutes: null })),
    siteOpen: vi.fn(async () => ({ passed: false })),
    siteForget: vi.fn(async () => undefined),
    siteState: vi.fn(async () => ({ known: false, needed: false })),
  } as LibraryPort;
}

function renderPage(port: LibraryPort) {
  const worksPort = {
    workDetail: vi.fn(async () => ({ folderId: "w1", coverage: "complete", cover: null, totalSizeBytes: 0, videos: [], stills: [], subfolders: [], others: [], alsoIn: [] })),
    workSummaries: vi.fn(async () => []),
    setWorkCover: vi.fn(async () => ({ cover: null })),
  };
  return render(
    <LibraryPage
      libraryPort={port}
      worksPort={worksPort as never}
      drivePort={{ listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })) } as never}
      sessionId={SESSION}
      accountKey="account-lc40"
      collectionsContent={() => null}
      onPublishFeedback={vi.fn()}
      importFolders={vi.fn(async () => undefined)}
      importStatus={IDLE}
      onImportStateChange={vi.fn()}
    />,
  );
}

async function waitFor<T>(read: () => T | null | undefined): Promise<T> {
  for (let attempt = 0; attempt < 60; attempt += 1) {
    const value = read();
    if (value) return value;
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
  }
  throw new Error("waitFor timed out");
}

async function openManualCode(container: HTMLElement): Promise<HTMLInputElement> {
  const title = await waitFor(() => container.querySelector<HTMLElement>(".mp-work-poster-wall .mp-work-poster-title"));
  fireEvent.doubleClick(title);
  const more = await waitFor(() => container.querySelector<HTMLElement>('button[aria-label="更多"]'));
  fireEvent.click(more);
  await screen.findByRole("menu", { name: "作品操作" });
  fireEvent.click(screen.getByRole("menuitem", { name: "手动填番号" }));
  return waitFor(() => container.querySelector<HTMLInputElement>(".mp-library-code input"));
}

afterEach(cleanup);
beforeEach(() => localStorage.clear());

describe("LC-40 manual code validation in the UI", () => {
  it("keeps the field open with 番号格式不对 under it and rolls the optimistic code back", async () => {
    const setManualCode = vi.fn(async () => {
      throw { code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" };
    });
    const works = [work("w1")];
    const { container } = renderPage(makePort(works, setManualCode));
    const input = await openManualCode(container);
    fireEvent.change(input, { target: { value: "???" } });
    fireEvent.submit(input.closest("form")!);

    expect(await screen.findByText("番号格式不对")).toBeInTheDocument();
    // UI-23: the field opens in the 番号 row itself, and field and buttons share the 40 px control height.
    const meta = container.querySelector(".mp-lib-meta")!;
    expect(meta.contains(input)).toBe(true);
    expect(input.closest("dd")?.previousElementSibling?.textContent).toBe("番号");
    const buttons = Array.from(input.closest("form")!.querySelectorAll("button"));
    expect(buttons).toHaveLength(2);
    for (const button of buttons) expect(button).not.toHaveClass("mp-btn--sm");
    expect(input).toBeInTheDocument();
    expect(input).toHaveValue("???");
    expect(setManualCode).toHaveBeenCalledWith({ expectedSessionId: SESSION, folderId: "w1", code: "???" });
    // The rolled-back code is the one the work detail already showed (checked once the field closes).
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(await waitFor(() => container.querySelector(".mp-lib-meta-plain"))).toHaveTextContent("ABP-w1");
    expect(screen.queryByText("???")).not.toBeInTheDocument();
  });

  it("closes the field after a successful save", async () => {
    const setManualCode = vi.fn(async () => undefined);
    const works = [work("w1")];
    const { container } = renderPage(makePort(works, setManualCode));
    const input = await openManualCode(container);
    fireEvent.change(input, { target: { value: "ABP-777" } });
    fireEvent.submit(input.closest("form")!);
    await act(async () => { await Promise.resolve(); });
    expect(container.querySelector(".mp-library-code input")).toBeNull();
    expect(setManualCode).toHaveBeenCalledWith({ expectedSessionId: SESSION, folderId: "w1", code: "ABP-777" });
  });
});
