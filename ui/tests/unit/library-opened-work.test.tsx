// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, renderHook, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { LibraryPort, LibraryTagsEditResult, LibraryWork, LibraryWorkDetail } from "../../src/domain/library";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import type { CollectionWorksPort } from "../../src/domain/collectionWorks";
import type { ScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import { flush, libraryDetail, libraryEntity, libraryWork, mountLibrary, openWork } from "./support/libraryPage";
import { useOpenedWorkHost } from "./support/openedWork";

// Review UI-B V1: a reload brings the first page only; the open work may stand behind it.

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const heading = () => document.querySelector(".mp-work-heading h1")?.textContent;
const crumb = () => document.querySelector(".mp-lib-trail-current")?.textContent;
const tag = (entityId: number, name: string) => ({ entityId, name, avatarEntryId: null });

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

/** The open work "a" with answers that come when the case says so: `details` and `codes` are in the order of the questions. */
function hostOpenedWork() {
  const details: ReturnType<typeof deferred<LibraryWorkDetail>>[] = [];
  const codes: ReturnType<typeof deferred<void>>[] = [];
  const ask = <T,>(questions: ReturnType<typeof deferred<T>>[]) => () => {
    const answer = deferred<T>();
    questions.push(answer);
    return answer.promise;
  };
  const libraryPort = { workDetail: ask(details), setManualCode: ask(codes) } as unknown as LibraryPort;
  const files = vi.fn(() => new Promise<never>(() => undefined));
  const worksPort = { workDetail: files } as unknown as CollectionWorksPort;
  const job = { refreshSubtitleStatus: vi.fn() } as unknown as ScrapeJob;
  const { result } = renderHook(() => {
    const [works, setWorks] = useState<LibraryWork[]>([libraryWork("a"), libraryWork("b")]);
    const [reads, setReads] = useState(0);
    const readAgain = (rows: LibraryWork[]) => { setWorks(rows); setReads((count) => count + 1); };
    return { setWorks, readAgain, opened: useOpenedWorkHost({ libraryPort, worksPort, sessionId: "s", selectedWork: "a", job, works, setWorks, reads, setPageError: vi.fn(), refreshSummary: vi.fn() }) };
  });
  return { result, details, codes, files, opened: () => result.current.opened };
}

it("a work of the second page is still there after 返回 from its actor", async () => {
  mountLibrary([], {
    entitiesPage: async ({ kind }) => ({ items: kind === "actor" ? [libraryEntity(1, "甲")] : [], nextCursor: null, total: kind === "actor" ? 1 : 0 }),
    worksPage: async ({ cursor, filter }) => filter.actorIds.length ? { works: [libraryWork("c")], nextCursor: null, total: 1 }
      : cursor ? { works: [libraryWork("b")], nextCursor: null, total: null }
        : { works: [libraryWork("a")], nextCursor: "a", total: 2 },
    workDetail: async ({ folderId }) => libraryDetail(folderId, [{ entityId: 1, name: "甲", avatarEntryId: null }]),
  });
  await flush();
  await flush();
  await openWork("b");
  const title = heading();
  expect(title).toContain("作品 b");
  fireEvent.click(document.querySelector(".mp-lib-person")!);
  await flush();
  // Another work in between does not take the place of the first one.
  await openWork("c");
  for (const step of ["actor", "work"]) {
    fireEvent.keyDown(document.body, { key: "Escape" });
    await flush();
    if (step === "actor") expect(document.querySelector(".mp-lib-entity-header h1")?.textContent).toBe("甲");
  }
  expect(heading()).toBe(title);
  expect(crumb()).toBe("作品 b");
});

it("a new number of a work that the list has lost shows at once and goes back when it is refused", async () => {
  let refuse!: () => void;
  const libraryPort = {
    workDetail: vi.fn(async ({ folderId }: { folderId: string }) => libraryDetail(folderId, [])),
    setManualCode: vi.fn(() => new Promise<void>((_yes, no) => { refuse = () => no({ code: "network_failed" }); })),
  } as unknown as LibraryPort;
  const job = { refreshSubtitleStatus: vi.fn() } as unknown as ScrapeJob;
  const { result } = renderHook(() => {
    const [works, setWorks] = useState<LibraryWork[]>([libraryWork("b")]);
    const [reads, setReads] = useState(0);
    const readAgain = (rows: LibraryWork[]) => { setWorks(rows); setReads((count) => count + 1); };
    return { readAgain, opened: useOpenedWorkHost({ libraryPort, sessionId: "s", selectedWork: "b", job, works, setWorks, reads, setPageError: vi.fn(), refreshSummary: vi.fn() }) };
  });
  await act(async () => {});
  act(() => result.current.readAgain([libraryWork("a")]));
  expect(result.current.opened.openedWork?.folderId).toBe("b");
  let saved!: Promise<string>;
  act(() => { saved = result.current.opened.saveCode("NEW-1"); });
  // F5: the details that are read after the reload still hold the old number; it does not come back with them.
  await act(async () => {});
  expect(result.current.opened.openedWork?.manualCode).toBe("NEW-1");
  await act(async () => { refuse(); await saved; });
  expect(result.current.opened.openedWork?.manualCode).toBeNull();
});

it("F5 a work that is scraped under 未刮削 shows its new title and state although the list has lost it", async () => {
  const works = [libraryWork("a", { state: "unscraped", title: null }), libraryWork("b", { state: "unscraped", title: null })];
  const workDetail = vi.fn(async ({ folderId }: { folderId: string }) => {
    const { title, state } = works.find((work) => work.folderId === folderId)!;
    return { ...libraryDetail(folderId, []), title, state };
  });
  mountLibrary(works, {
    workDetail,
    worksPage: async ({ filter }) => {
      const rows = works.filter((work) => !filter.state || work.state === filter.state).map((work) => ({ ...work }));
      return { works: rows, nextCursor: null, total: rows.length };
    },
    scrapeCommit: async () => { Object.assign(works[0]!, { state: "scraped", title: "新标题" }); return { opIds: [] }; },
  });
  await flush();
  fireEvent.click(within(screen.getByRole("group", { name: "刮削状态" })).getByRole("button", { name: /^未刮削/ }));
  await flush();
  await openWork("a");
  expect(heading()).toBe("ABP-a");
  const openMenu = () => fireEvent.click(document.querySelector('.mp-work-actions [aria-haspopup="menu"]')!);
  openMenu();
  fireEvent.click(screen.getByRole("menuitem", { name: "刮削" }));
  await flush(60);
  fireEvent.click(screen.getByRole("button", { name: /^写入云盘/ }));
  await flush();
  await flush();
  expect(heading()).toBe("新标题");
  expect(crumb()).toBe("新标题");
  openMenu();
  expect(screen.getByRole("menuitem", { name: "重新刮削" })).toBeTruthy();
  // The new values of the row are not a reload, so they are read once.
  const reads = workDetail.mock.calls.length;
  await flush(30);
  expect(workDetail).toHaveBeenCalledTimes(reads);
});

it("Q13 a scrape of the open work shows its people, tags, facts and files at once; a failed read keeps what is shown", async () => {
  const works = [libraryWork("a", { state: "unscraped" }), libraryWork("b")];
  let scraped = false;
  let fail = false;
  const workDetail = vi.fn(async ({ folderId }: { folderId: string }) => {
    if (fail) throw { code: "network_failed" };
    const base = libraryDetail(folderId, scraped ? [{ entityId: 7, name: "新演员", avatarEntryId: null }] : []);
    return scraped ? { ...base, studio: { entityId: 9, name: "新厂商", avatarEntryId: null }, tags: [{ entityId: 8, name: "新标签", avatarEntryId: null }] } : base;
  });
  const files = vi.fn(async ({ folderId }: { folderId: string }) => ({ folderId, coverage: "complete" as const, cover: null, totalSizeBytes: 0, videos: [], stills: [], subfolders: [], others: [], alsoIn: [] }));
  mountLibrary(works, {
    workDetail,
    worksPage: async () => ({ works: works.map((work) => ({ ...work })), nextCursor: null, total: works.length }),
    // As in the core: a look-up whose works are all written has ended.
    async scrapeCommit(this: LibraryPort, { expectedSessionId, jobId }) {
      scraped = true;
      await this.scrapeCancel({ expectedSessionId, jobId });
      return { opIds: [] };
    },
  }, {}, { workDetail: files });
  await flush();
  await openWork("a");
  const facts = () => document.querySelector(".mp-lib-metadata")?.textContent ?? document.body.textContent ?? "";
  expect(facts()).not.toContain("新演员");
  const fileReads = files.mock.calls.length;
  const scrape = async () => {
    fireEvent.click(document.querySelector('.mp-work-actions [aria-haspopup="menu"]')!);
    fireEvent.click(screen.getByRole("menuitem", { name: /刮削$/ }));
    await flush(60);
    fireEvent.click(screen.getByRole("button", { name: /^写入云盘/ }));
    await flush();
    await flush();
  };
  await scrape();
  for (const text of ["新演员", "新标签", "新厂商"]) expect(facts()).toContain(text);
  expect(files.mock.calls.length).toBeGreaterThan(fileReads);
  const reads = workDetail.mock.calls.length;
  fail = true;
  await scrape();
  expect(workDetail.mock.calls.length).toBeGreaterThan(reads);
  expect(facts()).toContain("新演员");
});

it("Q13 details that are read again do not take back a tag that is still being saved", async () => {
  const detail = { ...libraryDetail("a", []), tags: [{ entityId: 1, name: "旧标签", avatarEntryId: null }] };
  let finish!: () => void;
  const port = { tagsEdit: vi.fn(() => new Promise<void>((resolve) => { finish = resolve; })) } as unknown as LibraryPort;
  const onChanged = vi.fn();
  const section = (value: typeof detail) => <MetadataSection detail={value} subtitleCount={0} subtitleNames={[]} thumbnailUrls={new Map()} tagOptions={[]} port={port} sessionId="s"
    onOpenEntity={vi.fn()} onOpenTag={vi.fn()} onChanged={onChanged} displayTitle="作品 a" />;
  const view = render(section(detail));
  fireEvent.click(screen.getByRole("button", { name: "删除标签 旧标签" }));
  expect(screen.queryByText("旧标签")).toBeNull();
  view.rerender(section({ ...detail, tags: [...detail.tags] }));
  expect(screen.queryByText("旧标签")).toBeNull();
  await act(async () => finish());
  expect(onChanged).toHaveBeenCalledTimes(1);
  view.rerender(section({ ...detail, tags: [{ entityId: 2, name: "刮削标签", avatarEntryId: null }] }));
  expect(screen.getByText("刮削标签")).toBeTruthy();
});

it("Q13 a work whose details cannot be read shows the failure, not the details of the work before", async () => {
  const libraryPort = {
    workDetail: vi.fn(async ({ folderId }: { folderId: string }) => {
      if (folderId === "b") throw { code: "network_failed" };
      return libraryDetail(folderId, []);
    }),
  } as unknown as LibraryPort;
  const job = { refreshSubtitleStatus: vi.fn() } as unknown as ScrapeJob;
  const works = [libraryWork("a"), libraryWork("b")];
  const setWorks = vi.fn();
  const { result, rerender } = renderHook(({ selectedWork }) => useOpenedWorkHost({ libraryPort, sessionId: "s", selectedWork, job, works, setWorks, setPageError: vi.fn(), refreshSummary: vi.fn() }), { initialProps: { selectedWork: "a" } });
  await act(async () => {});
  expect(result.current.detail?.folderId).toBe("a");
  rerender({ selectedWork: "b" });
  await act(async () => {});
  expect(result.current.detail).toBeNull();
  expect(result.current.detailError).not.toBe("");
});

it("G2 details that cannot be read show the failure, also when the list was read again before they came", async () => {
  const { result, details, opened } = hostOpenedWork();
  act(() => result.current.readAgain([libraryWork("a"), libraryWork("b")]));
  expect(details).toHaveLength(2);
  await act(async () => details[0]!.reject({ code: "network_failed" }));
  // The newer question is still open.
  expect(opened().detailError).toBe("");
  await act(async () => details[1]!.reject({ code: "network_failed" }));
  expect(opened().detail).toBeNull();
  expect(opened().detailError).not.toBe("");
  act(() => result.current.readAgain([libraryWork("a")]));
  await act(async () => details[2]!.resolve(libraryDetail("a", [])));
  expect(opened().detail?.folderId).toBe("a");
  expect(opened().detailError).toBe("");
});

it("G2 the details and the files are read again after a read of the list, not for a list that only changed", async () => {
  const { result, details, files } = hostOpenedWork();
  await act(async () => details[0]!.resolve(libraryDetail("a", [])));
  act(() => result.current.setWorks((rows) => [...rows, libraryWork("c")]));
  expect(details).toHaveLength(1);
  expect(files).toHaveBeenCalledTimes(1);
  act(() => result.current.readAgain([libraryWork("a")]));
  expect(details).toHaveLength(2);
  expect(files).toHaveBeenCalledTimes(2);
});

it.each(["saved", "refused"])("G3 a number that is %s reads neither the details nor the files again", async (end) => {
  const { details, codes, files, opened } = hostOpenedWork();
  await act(async () => details[0]!.resolve(libraryDetail("a", [])));
  let saved!: Promise<string>;
  act(() => { saved = opened().saveCode("NEW-1"); });
  expect(opened().openedWork?.manualCode).toBe("NEW-1");
  expect(opened().detail?.manualCode).toBe("NEW-1");
  await act(async () => { if (end === "saved") codes[0]!.resolve(); else codes[0]!.reject({ code: "network_failed" }); await saved; });
  expect(opened().openedWork?.manualCode).toBe(end === "saved" ? "NEW-1" : null);
  expect(details).toHaveLength(1);
  expect(files).toHaveBeenCalledTimes(1);
});

it("G3 a saved number stays when the list was read while it was being saved", async () => {
  const { result, codes, opened } = hostOpenedWork();
  let saved!: Promise<string>;
  act(() => { saved = opened().saveCode("NEW-1"); });
  act(() => result.current.readAgain([libraryWork("a", { manualCode: "OLD-1" })]));
  await act(async () => { codes[0]!.resolve(); await saved; });
  expect(opened().openedWork?.manualCode).toBe("NEW-1");
});

it("G3 a refused number takes back the number only, not what was read while it was being saved", async () => {
  const { result, details, codes, opened } = hostOpenedWork();
  await act(async () => details[0]!.resolve({ ...libraryDetail("a", []), manualCode: "OLD-1" }));
  act(() => result.current.setWorks([libraryWork("a", { manualCode: "OLD-1" })]));
  let saved!: Promise<string>;
  act(() => { saved = opened().saveCode("NEW-1"); });
  act(() => result.current.readAgain([libraryWork("a", { manualCode: "OLD-1", title: "新标题", state: "nfo" })]));
  await act(async () => details.at(-1)!.resolve({ ...libraryDetail("a", [tag(7, "新演员")]), manualCode: "OLD-1", tags: [tag(8, "新标签")] }));
  expect(opened().detail?.manualCode).toBe("NEW-1");
  await act(async () => { codes[0]!.reject({ code: "network_failed" }); await saved; });
  expect(opened().openedWork).toMatchObject({ manualCode: "OLD-1", title: "新标题", state: "nfo" });
  expect(opened().detail).toMatchObject({ manualCode: "OLD-1", actors: [{ name: "新演员" }], tags: [{ name: "新标签" }] });
});

/** The page with the open work "a" and two tags; `details` and `edits` are answered by the case. */
async function openTaggedWork() {
  const old = { ...libraryDetail("a", []), tags: [tag(1, "旧标签"), tag(2, "留标签")] };
  const details: ReturnType<typeof deferred<LibraryWorkDetail>>[] = [];
  const edits: ReturnType<typeof deferred<LibraryTagsEditResult>>[] = [];
  const files = vi.fn(async ({ folderId }: { folderId: string }) => ({ folderId, coverage: "complete" as const, cover: null, totalSizeBytes: 0, videos: [], stills: [], subfolders: [], others: [], alsoIn: [] }));
  mountLibrary([], {
    worksPage: async () => ({ works: [libraryWork("a")], nextCursor: null, total: 1 }),
    workDetail: () => { const answer = deferred<LibraryWorkDetail>(); details.push(answer); return answer.promise; },
    tagsEdit: () => { const answer = deferred<LibraryTagsEditResult>(); edits.push(answer); return answer.promise; },
  }, {}, { workDetail: files });
  await flush();
  await openWork("a");
  await act(async () => details[0]!.resolve(old));
  const remove = (name: string) => fireEvent.click(screen.getByRole("button", { name: `删除标签 ${name}` }));
  return { old, details, edits, files, remove };
}

it("G3 a finished tag edit reads the details once more and the files not at all", async () => {
  const { details, edits, files, remove } = await openTaggedWork();
  expect(details).toHaveLength(1);
  expect(files).toHaveBeenCalledTimes(1);
  remove("旧标签");
  await act(async () => edits[0]!.resolve({ tags: [], opIds: [] }));
  expect(details).toHaveLength(2);
  expect(files).toHaveBeenCalledTimes(1);
});

it.each(["before", "after"])("G4 details asked for before a tag edit that come right %s its end do not bring the old tag back", async (when) => {
  const { old, details, edits, remove } = await openTaggedWork();
  fireEvent.keyDown(document.body, { key: "F5" });
  await flush();
  expect(details).toHaveLength(2);
  remove("旧标签");
  const answers = [() => details[1]!.resolve({ ...old, tags: [...old.tags] }), () => edits[0]!.resolve({ tags: [], opIds: [] })];
  await act(async () => { for (const answer of when === "before" ? answers : answers.reverse()) answer(); });
  expect(details).toHaveLength(3);
  await act(async () => details[2]!.reject({ code: "network_failed" }));
  expect(screen.queryByText("旧标签")).toBeNull();
  // The next edit is refused: the tags go back to those after the first one.
  remove("留标签");
  expect(screen.queryByText("留标签")).toBeNull();
  await act(async () => edits[1]!.reject({ code: "network_failed" }));
  expect(screen.getByText("留标签")).toBeTruthy();
  expect(screen.queryByText("旧标签")).toBeNull();
});

it("G4 a refused tag edit goes back to the tags that were read while it was being saved", async () => {
  const detail = { ...libraryDetail("a", []), tags: [tag(1, "旧标签")] };
  const edit = deferred<void>();
  const port = { tagsEdit: () => edit.promise } as unknown as LibraryPort;
  const section = (value: typeof detail) => <MetadataSection detail={value} subtitleCount={0} subtitleNames={[]} thumbnailUrls={new Map()} tagOptions={[]} port={port} sessionId="s"
    onOpenEntity={vi.fn()} onOpenTag={vi.fn()} displayTitle="作品 a" />;
  const view = render(section(detail));
  fireEvent.click(screen.getByRole("button", { name: "删除标签 旧标签" }));
  view.rerender(section({ ...detail, tags: [tag(1, "旧标签"), tag(2, "刮削标签")] }));
  expect(screen.queryByText("旧标签")).toBeNull();
  await act(async () => edit.reject({ code: "network_failed" }));
  expect(screen.getByText("旧标签")).toBeTruthy();
  expect(screen.getByText("刮削标签")).toBeTruthy();
});
