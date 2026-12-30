// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { LibraryPort, ScrapeEvent } from "../../src/domain/library";
import { flush, libraryWork, mountLibrary } from "./support/libraryPage";
import { pageJob } from "./support/scrapeJob";

afterEach(() => { cleanup(); localStorage.clear(); });

const works = ["a", "b", "c"].map((id) => libraryWork(id, { state: "unscraped" }));

async function mount(overrides: Partial<Record<keyof LibraryPort, unknown>> = {}) {
  const emit: { look?: (event: ScrapeEvent) => void } = {};
  const scrapePreview = vi.fn(async (_input: { folderIds: string[] }) => ({ jobId: "job" }));
  const port = {
    onScrapeProgress: vi.fn(async (handler: (event: ScrapeEvent) => void) => { emit.look = handler; return () => undefined; }),
    scrapePreview,
    scrapeStatus: vi.fn(async () => { throw { code: "operation_not_found" }; }),
    scrapeResults: vi.fn(async () => ({ rows: [], nextCursor: null })),
    writeOpsList: vi.fn(async () => []),
    ...overrides,
  };
  const notice = vi.fn();
  const openResults = vi.fn();
  mountLibrary(works, port as Partial<LibraryPort>, {}, {}, { onPublishFeedback: notice, openResults });
  await flush();
  return { port, scrapePreview, notice, openResults, emit };
}

const card = (id: string) => document.querySelector<HTMLElement>(`.mp-work-poster-wall [data-work-id="${id}"]`)!;
const panel = () => screen.queryByRole("complementary", { name: "刮削预览" });

async function scrapeSelection(ids: string[]) {
  ids.forEach((id, index) => fireEvent.click(card(id).querySelector(".mp-work-poster-title")!, { ctrlKey: index > 0 }));
  fireEvent.contextMenu(card(ids[0]!));
  fireEvent.click(await screen.findByRole("menuitem", { name: "刮削" }));
}

function confirmOptions() {
  fireEvent.click(screen.getByRole("button", { name: "开始刮削" }));
}

it("sct_7_all_unscraped_works_are_looked_up_from_the_page_with_one_notice_that_opens_the_results", async () => {
  const { port, notice, openResults, emit } = await mount();
  fireEvent.click(screen.getByRole("button", { name: "刮削全部未刮削" }));
  confirmOptions();
  // UX-01: said and known in the same frame, before the list is read.
  expect(notice).toHaveBeenCalledTimes(1);
  expect(notice).toHaveBeenCalledWith("正在查找未刮削的作品", "check", { label: "查看", onClick: expect.any(Function) });
  expect(pageJob().getState().lookup).toMatchObject({ visible: true, running: true });
  expect(panel()).toBeNull();
  await waitFor(() => expect(port.scrapePreview).toHaveBeenCalledTimes(1));
  await flush();
  act(() => emit.look!({ sessionId: "s", jobId: "job", folderId: "a", attempt: 1, outcome: { kind: "not_found" } }));
  expect(panel()).toBeNull();
  expect(document.querySelector(".mp-library-page")!.textContent).not.toMatch(/预览|获取中|正在查找/);
  // D3b: nothing on the page waits for the look-up.
  expect(screen.getByRole("button", { name: "刮削全部未刮削" })).toBeEnabled();
  expect(openResults).not.toHaveBeenCalled();
  act(() => notice.mock.calls[0]![2].onClick());
  expect(openResults).toHaveBeenCalledTimes(1);
  await flush();
  expect(port.scrapeResults).toHaveBeenCalledTimes(1);
});

it("sct_7_a_selection_of_many_works_says_how_many_and_a_single_work_keeps_its_panel", async () => {
  const { scrapePreview, notice } = await mount();
  await scrapeSelection(["a", "b"]);
  confirmOptions();
  expect(notice).toHaveBeenCalledWith("正在查找 2 部作品", "check", expect.objectContaining({ label: "查看" }));
  expect(panel()).toBeNull();
  await waitFor(() => expect(scrapePreview).toHaveBeenCalledTimes(1));
  expect([...scrapePreview.mock.calls[0]![0].folderIds].sort()).toEqual(["a", "b"]);
  await scrapeSelection(["c"]);
  expect(panel()).toBeVisible();
  expect(panel()!.querySelectorAll(".mp-scrape-row")).toHaveLength(1);
  expect(notice).toHaveBeenCalledTimes(1);
});

it("sct_7_a_refused_look_up_is_told_on_the_page", async () => {
  await mount({ scrapePreview: vi.fn(async () => { throw { code: "ipc_failed" }; }) });
  fireEvent.click(screen.getByRole("button", { name: "刮削全部未刮削" }));
  confirmOptions();
  await flush();
  expect(screen.getByRole("alert")).toHaveTextContent("操作失败，请重试");
  expect(pageJob().getState().lookup.visible).toBe(false);
});
