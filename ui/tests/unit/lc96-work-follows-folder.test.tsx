// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useWorkDetail } from "../../src/components/works/useWorkDetail";
import type { CollectionWorksPort, WorkDetail, WorkSummary } from "../../src/domain/collectionWorks";
import type { DriveEntry } from "../../src/domain/drive";
import type { LibrarySubtitleChanged, LibrarySubtitleStatus } from "../../src/domain/library";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { createSyntheticLibrary } from "../../preview/scenarios/library";
import { zhCN } from "../../src/locales/zh-CN";
import { flush, libraryDetail, libraryWork, mountLibrary, openWork } from "./support/libraryPage";
import { useScrapeJob } from "./support/scrapeJob";

beforeEach(() => localStorage.clear());
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

const entry = (id: string, name: string, category: DriveEntry["category"]): DriveEntry => ({
  id, name, kind: "file", category, sizeBytes: 1, modifiedAt: null, starred: false,
});

function workDetail(folderId: string, coverId: string, source: "videoFrame" | "auto"): WorkDetail {
  const video = entry(`${folderId}-video`, "work.mp4", "video");
  return {
    folderId,
    coverage: "complete",
    cover: { entryId: coverId, modifiedAt: null, source },
    totalSizeBytes: 1,
    videos: [{ entry: video, subtitleEntryIds: [], history: null }],
    stills: [],
    subfolders: [],
    others: [],
    alsoIn: [],
  };
}

it("lc96_a_new_cover_shows_on_the_open_page_after_the_folder_changed", async () => {
  const listeners = new Set<(event: { parents: (string | null)[] }) => void>();
  const second = deferred<WorkDetail>();
  let calls = 0;
  const files = vi.fn(({ folderId }: { folderId: string }) => {
    calls += 1;
    return calls === 1
      ? Promise.resolve(workDetail(folderId, `${folderId}-video`, "videoFrame"))
      : second.promise;
  });
  const { unmount } = mountLibrary([libraryWork("a")], {
    worksPage: async () => ({ works: [libraryWork("a")], nextCursor: null, total: 1 }),
  }, {
    subscribeChanges: (_input: unknown, onEvent: (event: { parents: (string | null)[] }) => void) => {
      listeners.add(onEvent);
      return () => listeners.delete(onEvent);
    },
  }, {
    workDetail: files,
    workCoverImage: async ({ entryId }: { entryId: string }) => ({ url: `https://thumb.invalid/${entryId}` }),
  });
  await flush();
  await openWork("a");
  const cover = () => document.querySelector<HTMLElement>(".mp-work-cover");
  await waitFor(() => expect(cover()).toHaveAttribute("data-work-thumbnail", "a-video"));

  act(() => {
    for (const listener of listeners) listener({ parents: ["other", "a"] });
  });
  await waitFor(() => expect(files).toHaveBeenCalledTimes(2));
  expect(cover()).toHaveAttribute("data-work-thumbnail", "a-video");

  await act(async () => {
    second.resolve(workDetail("a", "a-cover", "auto"));
    await Promise.resolve();
  });
  await waitFor(() => expect(cover()).toHaveAttribute("data-work-thumbnail", "a-cover"));
  expect(document.querySelector(".mp-work-heading h1")).toHaveTextContent("作品 a");
  unmount();
});

it("lc96_another_folder_causes_no_read", async () => {
  const workDetail = vi.fn(async ({ folderId }: { folderId: string }) => libraryDetail(folderId, []));
  const port = { workDetail };
  const stop = vi.fn();
  let announce!: (event: { parents: (string | null)[] }) => void;
  const subscribe = vi.fn((_input: { expectedSessionId: string }, onEvent: (event: { parents: (string | null)[] }) => void) => {
    announce = onEvent;
    return stop;
  });
  const { unmount } = renderHook(() => useWorkDetail(port, "session", "a", subscribe));
  await waitFor(() => expect(workDetail).toHaveBeenCalledTimes(1));

  await act(async () => {
    announce({ parents: ["b", null] });
    await Promise.resolve();
  });
  expect(workDetail).toHaveBeenCalledTimes(1);

  unmount();
  expect(stop).toHaveBeenCalledTimes(1);
});

it("lc96_events_of_one_tick_are_one_read", async () => {
  const workDetail = vi.fn(async ({ folderId }: { folderId: string }) => libraryDetail(folderId, []));
  const port = { workDetail };
  let announce!: (event: { parents: (string | null)[] }) => void;
  const subscribe = (_input: { expectedSessionId: string }, onEvent: (event: { parents: (string | null)[] }) => void) => {
    announce = onEvent;
    return () => undefined;
  };
  renderHook(() => useWorkDetail(port, "session", "a", subscribe));
  await waitFor(() => expect(workDetail).toHaveBeenCalledTimes(1));

  await act(async () => {
    announce({ parents: ["a"] });
    announce({ parents: ["a", "elsewhere"] });
    announce({ parents: [null, "a"] });
    await Promise.resolve();
  });
  await waitFor(() => expect(workDetail).toHaveBeenCalledTimes(2));
  await flush();
  expect(workDetail).toHaveBeenCalledTimes(2);
});

it("lc96_collections_page_follows_the_folder_too", async () => {
  const folder: DriveEntry = {
    id: "film", name: "示例作品", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false,
  };
  const { port } = createSyntheticCollections(() => "account", (_account, id) => id === folder.id ? folder : null);
  const collection = await port.create({ expectedSessionId: "session", name: "片单" });
  await port.setMemberships({
    expectedSessionId: "session",
    entryIds: [folder.id],
    addCollectionIds: [collection.collectionId],
    removeCollectionIds: [],
  });
  let coverId = "film-video";
  const details = vi.fn(async ({ folderId }: { folderId: string }) =>
    workDetail(folderId, coverId, coverId === "film-video" ? "videoFrame" : "auto"));
  const summary = (): WorkSummary => ({
    folderId: folder.id,
    coverage: "complete",
    isWork: true,
    videoCount: 1,
    imageCount: 0,
    subtitleCount: 0,
    countsTruncated: false,
    cover: { entryId: coverId, modifiedAt: null, source: coverId === "film-video" ? "videoFrame" : "auto" },
    firstVideoId: "film-video",
    resume: null,
  });
  const listeners = new Set<(event: { parents: (string | null)[] }) => void>();
  const worksPort = {
    workSummaries: vi.fn(async ({ folderIds }: { folderIds: string[] }) => folderIds.map(summary)),
    workDetail: details,
    setWorkCover: vi.fn(),
  } satisfies CollectionWorksPort;
  const drive = {
    listDirectory: vi.fn(async () => ({ items: [folder], nextCursor: null })),
    subscribeChanges: vi.fn((_input: { expectedSessionId: string }, onEvent: (event: { parents: (string | null)[] }) => void) => {
      listeners.add(onEvent);
      return () => listeners.delete(onEvent);
    }),
    requestThumbnailHandles: vi.fn(async ({ entries }: { entries: { entryId: string }[] }) =>
      entries.map(({ entryId }) => ({ entryId, url: `https://thumb.invalid/${entryId}` }))),
  };
  render(<CollectionsPage port={port} sessionId="session" drivePort={drive} worksPort={worksPort}
    onPublishFeedback={vi.fn()} />);
  await flush();
  const tree = await screen.findByRole("tree", { name: "片单树" });
  fireEvent.click(within(tree).getByRole("button", { name: "片单" }));
  const option = await screen.findByRole("option", { name: /示例作品/ });
  fireEvent.doubleClick(option);
  const cover = () => document.querySelector<HTMLElement>(".mp-work-cover");
  await waitFor(() => expect(cover()).toHaveAttribute("data-work-thumbnail", "film-video"));
  const reads = details.mock.calls.length;

  coverId = "film-cover";
  act(() => {
    for (const listener of listeners) listener({ parents: ["film"] });
  });
  await waitFor(() => expect(cover()).toHaveAttribute("data-work-thumbnail", "film-cover"));
  await flush();
  expect(details).toHaveBeenCalledTimes(reads + 1);
  expect(document.querySelector(".mp-work-heading h1")).toHaveTextContent("示例作品");
});

it("lc96_found_subtitle_shows_without_reopening", async () => {
  let hasSubtitle = false;
  let emitSubtitle: ((event: LibrarySubtitleChanged) => void) | undefined;
  const files = vi.fn(async ({ folderId }: { folderId: string }) => ({
    ...workDetail(folderId, "a-video", "videoFrame"),
    others: hasSubtitle
      ? [entry("a-subtitle", "ABP-102.zh.srt", "other")]
      : [],
  }));
  const enqueue = vi.fn(async () => undefined);
  mountLibrary([libraryWork("a", { code: "ABP-102", hasSubtitle: false, subtitleCount: 0 })], {
    subtitleEnqueue: enqueue,
    subtitleStatus: async ({ folderIds }) => folderIds.map((folderId): LibrarySubtitleStatus => ({
      folderId, state: "none", source: null, lang: null, error: null,
    })),
    onSubtitleChanged: (handler) => {
      emitSubtitle = handler;
      return () => { emitSubtitle = undefined; };
    },
  }, {}, { workDetail: files });
  await flush();
  await openWork("a");
  expect(await screen.findByText(zhCN.library.metadata.subtitleNone)).toBeVisible();
  expect(files).toHaveBeenCalledTimes(1);

  fireEvent.click(document.querySelector('.mp-work-actions [aria-haspopup="menu"]')!);
  fireEvent.click(screen.getByRole("menuitem", { name: "查找字幕" }));
  expect(enqueue).toHaveBeenCalledWith({ expectedSessionId: "s", folderIds: ["a"] });
  expect(screen.getByText(zhCN.library.metadata.subtitlePending)).toBeVisible();

  hasSubtitle = true;
  act(() => {
    emitSubtitle?.({
      sessionId: "another-session",
      status: { folderId: "a", state: "done", source: "xunlei", lang: "zh-Hans", error: null },
    });
  });
  expect(files).toHaveBeenCalledTimes(1);

  act(() => {
    emitSubtitle?.({
      sessionId: "s",
      status: { folderId: "a", state: "done", source: "xunlei", lang: "zh-Hans", error: null },
    });
  });
  expect(await screen.findByText("ABP-102.zh.srt")).toBeVisible();
  expect(files).toHaveBeenCalledTimes(2);
  expect(document.querySelector(".mp-work-heading h1")).toHaveTextContent("作品 a");
});

it("lc96_failed_order_takes_the_state_back", async () => {
  const port = createSyntheticLibrary(() => "account");
  const request = deferred<void>();
  vi.spyOn(port, "subtitleEnqueue").mockImplementation(() => request.promise);
  // An earlier search that found nothing: the state the page must come back to.
  vi.spyOn(port, "subtitleStatus").mockResolvedValue([{ folderId: "a", state: "none", source: null, lang: null, error: null }]);
  let job!: ReturnType<typeof useScrapeJob>;
  function Harness() {
    job = useScrapeJob(port, "session", () => Promise.resolve(), []);
    return <>
      <button type="button" onClick={() => void job.findSubtitle(["a"])}>查找字幕</button>
      <output data-testid="state">{job.subtitleStates.a?.state ?? "absent"}</output>
      {job.error ? <span role="alert">{job.error}</span> : null}
    </>;
  }
  render(<Harness />);
  await flush();
  await act(async () => { await job.refreshSubtitleStatus(["a"]); });
  expect(screen.getByTestId("state")).toHaveTextContent("none");

  fireEvent.click(screen.getByRole("button", { name: "查找字幕" }));
  expect(screen.getByTestId("state")).toHaveTextContent("pending");
  expect(screen.queryByRole("alert")).toBeNull();

  await act(async () => {
    request.reject(new Error("refused"));
    await Promise.resolve();
  });
  await waitFor(() => expect(screen.getByTestId("state")).toHaveTextContent("none"));
  expect(screen.getByRole("alert")).toHaveTextContent(zhCN.library.scrape.error);
});

it("lc96_a_folder_inside_the_work_counts_too", async () => {
  const inside: DriveEntry = { ...entry("a-stills", "extrafanart", "other"), kind: "folder", category: "folder" };
  const port = { workDetail: vi.fn(async ({ folderId }: { folderId: string }) => ({ ...workDetail(folderId, "a-video", "videoFrame"), subfolders: [inside] })) };
  let announce!: (event: { parents: (string | null)[] }) => void;
  const subscribe = (_input: { expectedSessionId: string }, onEvent: typeof announce) => {
    announce = onEvent;
    return () => undefined;
  };
  const { result } = renderHook(() => useWorkDetail(port, "session", "a", subscribe));
  await waitFor(() => expect(result.current.detail?.folderId).toBe("a"));
  await act(async () => {
    announce({ parents: ["a-stills"] });
    await Promise.resolve();
  });
  await waitFor(() => expect(port.workDetail).toHaveBeenCalledTimes(2));
});

it("lc96_a_late_status_answer_never_covers_newer_news", async () => {
  const port = createSyntheticLibrary(() => "account");
  const answer = deferred<LibrarySubtitleStatus[]>();
  const state = (value: LibrarySubtitleStatus["state"]): LibrarySubtitleStatus =>
    ({ folderId: "a", state: value, source: null, lang: null, error: null });
  let announce!: (event: LibrarySubtitleChanged) => void;
  vi.spyOn(port, "subtitleStatus").mockImplementation(() => answer.promise);
  vi.spyOn(port, "onSubtitleChanged").mockImplementation((handler) => {
    announce = handler;
    return () => undefined;
  });
  const { result } = renderHook(() => useScrapeJob(port, "session", () => Promise.resolve(), []));
  await flush();
  let asked!: Promise<void>;
  act(() => { asked = result.current.refreshSubtitleStatus(["a"]); });
  act(() => announce({ sessionId: "session", status: state("done") }));
  await act(async () => {
    answer.resolve([state("running")]);
    await asked;
  });
  expect(result.current.subtitleStates.a?.state).toBe("done");
});
