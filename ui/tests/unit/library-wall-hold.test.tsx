// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import type { WorkSummary } from "../../src/domain/collectionWorks";
import type { LibraryPort, LibraryWorkPage } from "../../src/domain/library";
import { useLibraryTabScroll } from "../../src/features/library/hooks/useLibraryTabScroll";
import { flush, libraryEntity, libraryWork, mountLibrary, openActor, openSegment } from "./support/libraryPage";

// Review UI-B V12 (BRW-B21a): between two filled states of the wall there is no frame without rows,
// and the rows that wait for the answer cannot be clicked, opened or selected.

type WorksInput = Parameters<LibraryPort["worksPage"]>[0];
const HOLD_MS = 150;
const refused = { code: "network_failed", retry: "manual" };
const [a, b, c] = [libraryWork("a"), libraryWork("b"), libraryWork("c")];
const isCount = (input: WorksInput) => input.limit === 1;
const pageOf = (...works: LibraryWorkPage["works"]): LibraryWorkPage => ({ works, nextCursor: null, total: works.length });

const cardNodes = () => [...document.querySelectorAll<HTMLElement>(".mp-work-poster-wall [data-work-id]")];
const cards = () => cardNodes().map((node) => node.dataset.workId);
const selected = () => document.querySelectorAll('.mp-library-content [aria-selected="true"]').length;
const loading = () => document.querySelector(".mp-library-content .mp-loading-state") !== null;
const error = () => screen.queryByText("读取作品列表失败，请重试。");
const chip = (label: string) => within(document.querySelector<HTMLElement>(".mp-library-state-chips")!).getByRole("button", { name: new RegExp(`^${label}`) });
const settle = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
/** As a browser does it: nothing inside an inert part takes the pointer. */
const press = (node: Element) => {
  if (node.closest("[inert]")) return;
  fireEvent.click(node);
  fireEvent.doubleClick(node);
};

/** Every state of the wall that a frame could show: the number of its cards, or "loading". */
function watchFrames() {
  const frames: (number | "loading")[] = [];
  const look = () => { frames.push(cards().length || (loading() ? "loading" : 0)); };
  const observer = new MutationObserver(look);
  observer.observe(document.querySelector(".mp-library-content")!, { subtree: true, childList: true, attributes: true });
  onTestFinished(() => observer.disconnect());
  look();
  return frames;
}

const chooseSort = (label: string) => {
  fireEvent.click(document.querySelector(".mp-library-facets .mp-sort-trigger, .mp-library-facets .mp-sort-icon")!);
  fireEvent.click(screen.getByRole("menuitemradio", { name: label }));
};
const chooseActor = async () => {
  fireEvent.click(within(document.querySelector<HTMLElement>(".mp-library-entity-pickers")!).getByRole("button", { name: "演员" }));
  // The menu asks for its names 150 ms after it was opened.
  await settle(200);
  fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /甲/, hidden: true }));
};
const openWorksTab = () => fireEvent.click(within(screen.getByRole("group", { name: "影库分段" })).getByRole("button", { name: "作品" }));

/** The first reads are answered at once, the read after `hold` when the case says so. */
async function openWall(from: "作品" | "演员" = "作品") {
  let answer!: (page: LibraryWorkPage) => void;
  let fail!: (reason: unknown) => void;
  let held = false;
  mountLibrary([a, b], {
    entitiesPage: async ({ kind }) => ({ items: kind === "actor" ? [libraryEntity(1, "甲")] : [], nextCursor: null, total: 1 }),
    facets: async ({ kind }) => kind === "actor" ? [{ entityId: 1, name: "甲", count: 1, avatarEntryId: null }] : [],
    worksPage: (input) => held && !isCount(input)
      ? new Promise((yes, no) => { answer = yes; fail = no; })
      : Promise.resolve(input.filter.actorIds.length ? pageOf(a) : pageOf(a, b)),
  });
  await flush();
  if (from === "演员") { await openSegment("演员"); await openActor(1); }
  vi.useFakeTimers();
  held = true;
  return {
    answer: async (page: LibraryWorkPage) => { act(() => answer(page)); await settle(); },
    fail: async () => { act(() => fail(refused)); await settle(); },
  };
}

beforeEach(() => localStorage.clear());
afterEach(() => { cleanup(); vi.useRealTimers(); });

describe("Review UI-B V12: the wall after a change of filter, sort or place", () => {
  it("lc86_search_keeps_rows_until_the_answer", async () => {
    const host = await openWall();
    fireEvent.change(screen.getByRole("textbox", { name: "搜索番号、片名、演员…" }), { target: { value: "示例" } });
    await settle(150);
    await settle(500);
    expect(cards()).toEqual(["a", "b"]);
    expect(cardNodes()[0]?.closest("[inert]")).not.toBeNull();
    await host.answer(pageOf(c));
    expect(cards()).toEqual(["c"]);
  });
  const changes = [
    ["filter", "作品", () => fireEvent.click(chip("失败"))],
    ["sort", "作品", () => chooseSort("番号")],
    ["place, an actor in the chips", "作品", chooseActor],
    ["place, from an actor page to 作品", "演员", openWorksTab],
  ] as const;

  it.each(changes)("%s: the old rows stay until the answer, inert and not selected", async (_name, from, change) => {
    const host = await openWall(from);
    const before = cards();
    expect(before).toContain("a");
    fireEvent.click(cardNodes()[0]!);
    expect(selected()).toBe(1);
    const frames = watchFrames();

    await change();
    await settle();
    expect(cards()).toEqual(before);
    expect(selected()).toBe(0);
    for (const card of cardNodes()) {
      expect(card.closest("[inert]")).not.toBeNull();
      press(card.querySelector(".mp-work-poster-title")!);
    }
    fireEvent.keyDown(document.body, { key: "a", ctrlKey: true });
    await settle(HOLD_MS - 10);
    expect(cards()).toEqual(before);

    await host.answer(pageOf(c, a));
    expect(cards()).toEqual(["c", "a"]);
    expect(selected()).toBe(0);
    expect(document.querySelector(".mp-work-heading")).toBeNull();
    for (const card of cardNodes()) expect(card.closest("[inert]")).toBeNull();
    expect(frames).not.toContain(0);
    expect(frames).not.toContain("loading");
  });

  it.each(changes)("%s: after 150 ms the loading state takes the place of the old rows, without a gap", async (_name, from, change) => {
    const host = await openWall(from);
    const frames = watchFrames();
    await change();
    await settle(HOLD_MS - 1);
    expect(cards()).not.toEqual([]);
    await settle(1);
    expect(cards()).toEqual([]);
    expect(loading()).toBe(true);
    // Another change while the loading state is there does not blink either.
    fireEvent.click(chip("未刮削"));
    await settle(HOLD_MS);
    expect(loading()).toBe(true);
    await host.answer(pageOf(c));
    expect(cards()).toEqual(["c"]);
    expect(frames).not.toContain(0);
  });

  it.each(changes)("%s: a failed read takes the old rows away", async (_name, from, change) => {
    const host = await openWall(from);
    await change();
    await settle();
    await host.fail();
    expect(cards()).toEqual([]);
    expect(error()).not.toBeNull();
  });

  it("the old rows keep their scroll position, the new ones get the one of their tab", () => {
    function Host({ entityKey, rowsHeld }: { entityKey: string | null; rowsHeld: boolean }) {
      const scroll = useLibraryTabScroll({ accountKey: "account", segment: "works", selectedWork: null, entityKey, rowsHeld, changeSegment: vi.fn(),
        openWork: vi.fn(), openEntity: vi.fn(), openEntityRef: vi.fn(), openTag: vi.fn(), loadMore: vi.fn() });
      return <main data-testid="panel" ref={scroll.panelRef} onScroll={scroll.onScroll} />;
    }
    const { rerender } = render(<Host entityKey={null} rowsHeld={false} />);
    const panel = screen.getByTestId("panel");
    const scrollTo = (top: number) => { panel.scrollTop = top; fireEvent.scroll(panel); };
    scrollTo(420);
    rerender(<Host entityKey="actor:1" rowsHeld={false} />);
    scrollTo(60);
    rerender(<Host entityKey={null} rowsHeld />);
    expect(panel.scrollTop).toBe(60);
    // The page above the rows is gone, so the browser may move them; that is not a position of this tab.
    scrollTo(10);
    rerender(<Host entityKey={null} rowsHeld={false} />);
    expect(panel.scrollTop).toBe(420);
  });

  it("F2 the wall owns the position while the place has an anchor: the tab does not touch it", () => {
    function Host({ anchored, rowsHeld }: { anchored: boolean; rowsHeld: boolean }) {
      const scroll = useLibraryTabScroll({ accountKey: "account", segment: "works", selectedWork: null, entityKey: null, rowsHeld, anchored, changeSegment: vi.fn(),
        openWork: vi.fn(), openEntity: vi.fn(), openEntityRef: vi.fn(), openTag: vi.fn(), loadMore: vi.fn() });
      return <main data-testid="panel" ref={scroll.panelRef} onScroll={scroll.onScroll} />;
    }
    const { rerender } = render(<Host anchored={false} rowsHeld={false} />);
    const panel = screen.getByTestId("panel");
    panel.scrollTop = 420;
    fireEvent.scroll(panel);
    rerender(<Host anchored rowsHeld />);
    panel.scrollTop = 7;
    rerender(<Host anchored rowsHeld={false} />);
    expect(panel.scrollTop).toBe(7);
  });

  const waits = [
    ["the answer comes", async () => {}],
    ["the user looks at 演员 meanwhile", async () => {
      fireEvent.click(within(screen.getByRole("group", { name: "影库分段" })).getByRole("button", { name: "演员" }));
      await settle();
      openWorksTab();
      await settle(HOLD_MS);
    }],
    ["the read fails and is repeated", async (host: Awaited<ReturnType<typeof openWall>>) => {
      await host.fail();
      fireEvent.click(screen.getByRole("button", { name: "重试" }));
      await settle();
    }],
  ] as const;

  it.each(waits)("F4 作品 keeps its place while there are no rows, until %s", async (_name, meanwhile) => {
    const host = await openWall();
    const panel = screen.getByTestId("library-content-panel");
    const scrollTo = (top: number) => { panel.scrollTop = top; fireEvent.scroll(panel); };
    scrollTo(420);
    fireEvent.click(within(screen.getByRole("group", { name: "影库分段" })).getByRole("button", { name: "演员" }));
    await settle();
    fireEvent.doubleClick(document.querySelector('.mp-lib-actor[data-entity-id="1"]')!);
    await settle();
    await host.answer(pageOf(a));
    scrollTo(60);
    openWorksTab();
    await settle(HOLD_MS);
    expect(loading()).toBe(true);
    // A browser cuts the position to the height of the loading state.
    scrollTo(0);
    await meanwhile(host);
    await host.answer(pageOf(a, b));
    expect(cards()).toEqual(["a", "b"]);
    expect(panel.scrollTop).toBe(420);
  });

  it("继续观看 stays with the old rows and goes with them", async () => {
    const resume = { entryId: "v", positionMs: 1, durationMs: 2, updatedAtMs: 1 };
    const summary = { folderId: "a", resume, videoCount: 1 } as unknown as WorkSummary;
    let answer!: (page: LibraryWorkPage) => void;
    mountLibrary([a, b], {
      worksPage: (input) => input.filter.state === "failed" && !isCount(input) ? new Promise((yes) => { answer = yes; }) : Promise.resolve(pageOf(a, b)),
    }, {}, { workSummaries: async () => [summary] });
    await flush(50);
    const shelf = () => document.querySelector(".mp-library-shelves");
    expect(shelf()).not.toBeNull();
    fireEvent.click(chip("失败"));
    await flush();
    expect(shelf()?.closest("[inert]")).toBeTruthy();
    await act(async () => { answer(pageOf(b)); });
    await flush();
    expect(cards()).toEqual(["b"]);
    expect(shelf()).toBeNull();
  });
});
