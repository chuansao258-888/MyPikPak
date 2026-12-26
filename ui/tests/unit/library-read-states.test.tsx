// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { LibraryEntityPage, LibraryPort, LibraryWorkPage } from "../../src/domain/library";
import { flush, libraryDetail, libraryEntity, libraryWork, mountLibrary, openActor, openSegment, openWork } from "./support/libraryPage";
import { addStylesheets } from "./stylesheet-helpers";

type WorksInput = Parameters<LibraryPort["worksPage"]>[0];
type EntitiesInput = Parameters<LibraryPort["entitiesPage"]>[0];
const SNAPSHOT = "mypikpak:library:works:account";
const WALL_ERROR = "读取作品列表失败，请重试。";
const APPEND_ERROR = "加载更多作品失败，请重试。";
const ENTITY_APPEND_ERROR = "加载更多失败，请重试。";
const EMPTY = "还没有可显示的条目";

const refused = () => Promise.reject({ code: "network_failed", retry: "manual" });
/** The three small reads behind the chips ask for one row. */
const isCount = (input: WorksInput) => input.limit === 1;
const libraryOf = (all: LibraryWorkPage) => ({ worksPage: async (): Promise<LibraryWorkPage> => all });

/** An answer that a case gives when it wants to. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}
const answer = (step: () => void) => act(async () => { step(); await new Promise((done) => { setTimeout(done, 0); }); });

const cards = () => [...document.querySelectorAll(".mp-work-poster-wall [data-work-id]")].map((node) => node.getAttribute("data-work-id"));
const retry = () => screen.getByRole("button", { name: "重试" });
const chip = (label: string) => screen.getAllByRole("button").find((button) => button.textContent?.trim().startsWith(label))!;
const meta = () => document.querySelector(".mp-page-meta")?.textContent?.trim() ?? "";
const facetText = () => document.querySelector(".mp-library-state-chips")?.textContent ?? "";
const isPending = (button: HTMLElement) => button.getAttribute("aria-busy") === "true" || (button as HTMLButtonElement).disabled;

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const works = [libraryWork("a"), libraryWork("b")];
const actors = { items: [libraryEntity(1, "甲", { count: 1 })], nextCursor: null, total: 1, missingPhotos: 0 };
const entitiesPage = async ({ kind }: EntitiesInput): Promise<LibraryEntityPage> => kind === "actor" ? actors : { items: [], nextCursor: null, total: 0 };

/** Works answer for the whole library; the works of actor 1 come from `ofActor`. */
const byActor = (ofActor: (input: WorksInput) => Promise<LibraryWorkPage>) => async (input: WorksInput): Promise<LibraryWorkPage> =>
  input.filter.actorIds.includes(1) ? ofActor(input) : { works: isCount(input) ? works.slice(0, 1) : works, nextCursor: null, total: 2 };

describe("Review UI-B U3: the wall of the works page and of an entity page", () => {
  it("an actor page shows the loading state and never the works of the whole library", async () => {
    const page = deferred<LibraryWorkPage>();
    mountLibrary(works, { entitiesPage, worksPage: byActor((input) => isCount(input) ? Promise.resolve({ works: [], nextCursor: null, total: 0 }) : page.promise) });
    await flush();
    expect(cards()).toEqual(["a", "b"]);
    await openSegment("演员");
    await openActor(1);
    expect(cards()).toEqual([]);
    await flush(200);
    expect(document.querySelector(".mp-library-content .mp-loading-state")).not.toBeNull();
    await answer(() => page.resolve({ works: [works[1]!], nextCursor: null, total: 1 }));
    expect(cards()).toEqual(["b"]);
    expect(document.querySelector(".mp-library-content .mp-loading-state")).toBeNull();
  });

  it("a failed first page of an actor page is an error with 重试, without foreign works or numbers", async () => {
    let fail = true;
    mountLibrary(works, { entitiesPage, worksPage: byActor(async () => fail ? refused() : { works: [works[1]!], nextCursor: null, total: 1 }) });
    await flush();
    await openSegment("演员");
    await openActor(1);
    expect(screen.getByText(WALL_ERROR)).toBeTruthy();
    expect(cards()).toEqual([]);
    expect(facetText()).not.toMatch(/\d/);
    fail = false;
    fireEvent.click(retry());
    await flush();
    expect(cards()).toEqual(["b"]);
    expect(screen.queryByText(WALL_ERROR)).toBeNull();
    expect(facetText()).toContain("全部 1");
  });

  it("a failed state filter on the works page does not leave the rows of the old filter", async () => {
    mountLibrary(works, { worksPage: async (input) => input.filter.state === "failed" && !isCount(input) ? refused() : { works, nextCursor: null, total: 2 } });
    await flush();
    fireEvent.click(chip("失败"));
    await flush();
    expect(cards()).toEqual([]);
    expect(screen.getByText(WALL_ERROR)).toBeTruthy();
    expect(meta()).toBe("");
    fireEvent.click(chip("全部"));
    await flush();
    expect(cards()).toEqual(["a", "b"]);
    expect(meta()).toBe("2 部作品");
  });

  it.each(["作品", "演员"])("a failed later page keeps the rows and shows its own 重试 (%s)", async (place) => {
    const second = deferred<LibraryWorkPage>();
    let laterReads = 0;
    const paged = async (input: WorksInput): Promise<LibraryWorkPage> => {
      if (isCount(input)) return { works: [], nextCursor: null, total: 0 };
      if (!input.cursor) return { works: [works[0]!], nextCursor: "c1", total: 2 };
      laterReads += 1;
      return laterReads === 1 ? refused() : second.promise;
    };
    mountLibrary(works, { entitiesPage, worksPage: place === "演员" ? byActor(paged) : paged });
    await flush();
    if (place === "演员") { await openSegment("演员"); await openActor(1); }
    await flush();
    expect(laterReads).toBe(1);
    expect(cards()).toEqual(["a"]);
    expect(screen.getByText(APPEND_ERROR)).toBeTruthy();
    fireEvent.click(retry());
    await flush();
    // U5: the line stays with its button in the pending state until the answer is there.
    expect(screen.getByText(APPEND_ERROR)).toBeTruthy();
    expect(isPending(retry())).toBe(true);
    await answer(() => second.resolve({ works: [works[1]!], nextCursor: null, total: null }));
    expect(cards()).toEqual(["a", "b"]);
    expect(screen.queryByText(APPEND_ERROR)).toBeNull();
  });

  it("the first paint of the next start is the whole library, not the works of the last actor", async () => {
    mountLibrary(works, { entitiesPage, worksPage: byActor(async () => ({ works: [works[1]!], nextCursor: null, total: 1 })) });
    await flush();
    await openSegment("演员");
    await openActor(1);
    expect(cards()).toEqual(["b"]);
    expect((JSON.parse(localStorage.getItem(SNAPSHOT) ?? "[]") as { folderId: string }[]).map((work) => work.folderId)).toEqual(["a", "b"]);
  });

  it("nor the works of a director", async () => {
    mountLibrary(works, {
      worksPage: async (input) => input.filter.directorIds.length ? { works: [works[1]!], nextCursor: null, total: 1 } : { works, nextCursor: null, total: 2 },
      workDetail: async ({ folderId }) => ({ ...libraryDetail(folderId, []), directors: [{ entityId: 701, name: "監督", avatarEntryId: null }] }),
    });
    await flush();
    await openWork("a");
    fireEvent.click(screen.getByRole("button", { name: "監督" }));
    await flush();
    expect(cards()).toEqual(["b"]);
    expect(JSON.parse(localStorage.getItem(SNAPSHOT) ?? "[]")).toHaveLength(2);
  });

  it("a failed read proves nothing: 返回 from a work goes to the actor page and does not skip it", async () => {
    let broken = false;
    mountLibrary(works, {
      entitiesPage: async (input) => broken ? refused() : entitiesPage(input),
      worksPage: async (input) => ({ works: isCount(input) ? [] : works, nextCursor: null, total: 2 }),
      workDetail: async ({ folderId }) => libraryDetail(folderId, [{ entityId: 1, name: "甲", avatarEntryId: null }]),
    });
    await flush();
    broken = true;
    await openWork("a");
    fireEvent.click(document.querySelector(".mp-lib-person")!);
    await flush();
    expect(document.querySelector(".mp-lib-entity-header h1")?.textContent).toBe("甲");
    await openWork("b");
    fireEvent.keyDown(document.body, { key: "Escape" });
    await flush();
    expect(document.querySelector(".mp-lib-entity-header h1")?.textContent).toBe("甲");
  });
});

describe("Review UI-B U5: numbers and errors of the works page", () => {
  it("the length of the snapshot is no total, and the error stays pending until the answer of 重试", async () => {
    localStorage.setItem(SNAPSHOT, JSON.stringify(works));
    const again = deferred<LibraryWorkPage>();
    let reads = 0;
    mountLibrary(works, { worksPage: async (input) => isCount(input) ? refused() : ++reads === 1 ? refused() : again.promise });
    await flush();
    expect(cards()).toEqual(["a", "b"]);
    expect(meta()).toBe("");
    expect(facetText()).not.toMatch(/\d/);
    fireEvent.click(retry());
    await flush();
    expect(screen.getByText(WALL_ERROR)).toBeTruthy();
    expect(isPending(retry())).toBe(true);
    await answer(() => again.resolve({ works, nextCursor: null, total: 57 }));
    expect(screen.queryByText(WALL_ERROR)).toBeNull();
    expect(meta()).toBe("57 部作品");
    expect(facetText()).toContain("全部 57");
  });

  it("V2: 重试 also reads the numbers of the chips again, and with them 刮削全部未刮削", async () => {
    let fail = true;
    mountLibrary(works, { worksPage: async () => fail ? refused() : { works, nextCursor: null, total: 2 } });
    await flush();
    expect(screen.queryByRole("button", { name: "刮削全部未刮削" })).toBeNull();
    fail = false;
    fireEvent.click(retry());
    await flush();
    expect(facetText()).toBe("全部 2未刮削 2失败 2有字幕 2");
    expect(screen.getByRole("button", { name: "刮削全部未刮削" })).toBeTruthy();
  });

  it("V10: the progress list keeps the names of the works while a filter is read", async () => {
    mountLibrary(works, {
      worksPage: async (input) => input.filter.state === "failed" && !isCount(input) ? new Promise(() => undefined) : { works, nextCursor: null, total: 2 },
      writeOpsList: async () => [{ opId: "op-1", folderId: "a", step: "upload", error: "x" }],
    });
    await flush();
    fireEvent.click(chip("失败"));
    await flush();
    fireEvent.click(document.querySelector('[aria-haspopup="dialog"].mp-scrape-progress-button, .mp-library-page [aria-label^="写入未完成"]')!);
    expect(document.querySelector(".mp-scrape-progress-name")?.textContent).toBe("作品 a");
  });

  it("a count that could not be read is no 0", async () => {
    mountLibrary(works, { worksPage: async (input) => isCount(input) ? refused() : { works, nextCursor: null, total: 2 } });
    await flush();
    expect(facetText()).toContain("全部 2");
    expect(chip("未刮削").textContent).not.toMatch(/\d/);
    expect(chip("失败").textContent).not.toMatch(/\d/);
    expect(chip("有字幕").textContent).not.toMatch(/\d/);
  });

  it("a click on a state chip keeps the numbers in place while the rows are read", async () => {
    const page = deferred<LibraryWorkPage>();
    mountLibrary(works, { worksPage: async (input) => input.filter.state === "failed" && !isCount(input) ? page.promise : libraryOf({ works, nextCursor: null, total: 2 }).worksPage() });
    await flush();
    const before = facetText();
    expect(before).toMatch(/全部 2.*失败 2/);
    fireEvent.click(chip("失败"));
    await flush();
    expect(facetText()).toBe(before);
    await answer(() => page.resolve({ works: [works[0]!], nextCursor: null, total: 1 }));
    // V9: 全部 names all works of the place, not the ones of the chosen state.
    expect(facetText()).toBe(before);
    expect(meta()).toBe("1 部作品");
  });

  it("V9: 全部 shows all works of the place, whatever state was chosen when the numbers were read", async () => {
    const totalOf = ({ filter }: WorksInput) => (filter.actorIds.length ? 10 : 50) - (filter.state === "failed" ? 7 : 0) - (filter.subtitle ? 2 : 0);
    let fail = true;
    mountLibrary(works, { entitiesPage, worksPage: async (input) => fail && (isCount(input) || input.filter.state) ? refused() : { works, nextCursor: null, total: totalOf(input) } });
    await flush();
    await openSegment("演员");
    await openActor(1);
    // The host has answered for the place itself, not for its states.
    expect(facetText()).toBe("全部 10未刮削失败有字幕");
    fireEvent.click(chip("失败"));
    await flush();
    expect(chip("全部").textContent).not.toMatch(/\d/);
    fail = false;
    fireEvent.click(retry());
    await flush();
    expect(facetText()).toBe("全部 10未刮削 10失败 3有字幕 8");
  });
});

describe("Review UI-B U5 and CONS-R10: 演员, 系列, 厂商, 标签", () => {
  const kinds = [["演员", "actor", "位演员"], ["系列", "series", "个系列"], ["厂商", "studio", "家厂商"], ["标签", "tag", "个标签"]] as const;

  it.each(kinds)("%s after a failed first read: the error with 重试, no empty text and no number", async (label, kind) => {
    const again = deferred<LibraryEntityPage>();
    let reads = 0;
    mountLibrary(works, { ...libraryOf({ works, nextCursor: null, total: 2 }), entitiesPage: async (input) => input.kind !== kind ? entitiesPage(input) : ++reads === 1 ? refused() : again.promise });
    await flush();
    await openSegment(label);
    const state = document.querySelector(".mp-library-content .mp-error-state")!;
    expect(state.classList.contains("mp-error-state--inline")).toBe(false);
    expect(screen.queryByText(EMPTY)).toBeNull();
    expect(meta()).toBe("");
    fireEvent.click(retry());
    await flush();
    expect(document.querySelector(".mp-library-content .mp-error-state")).not.toBeNull();
    expect(isPending(retry())).toBe(true);
    await answer(() => again.resolve({ items: [libraryEntity(7, "名称", { kind })], nextCursor: null, total: 1 }));
    expect(document.querySelector(".mp-error-state")).toBeNull();
    expect(screen.getAllByText("名称").length).toBeGreaterThan(0);
    expect(meta()).toContain("1");
  });

  it("says that a list is empty only after a successful answer", async () => {
    const page = deferred<LibraryEntityPage>();
    mountLibrary(works, { ...libraryOf({ works, nextCursor: null, total: 2 }), entitiesPage: async (input) => input.kind === "series" ? page.promise : entitiesPage(input) });
    await flush();
    await openSegment("系列");
    expect(screen.queryByText(EMPTY)).toBeNull();
    expect(meta()).toBe("");
    await answer(() => page.resolve({ items: [], nextCursor: null, total: 0 }));
    expect(screen.getByText(EMPTY)).toBeTruthy();
    expect(meta()).toContain("0");
  });

  it("a failed search does not show the rows and the number of the last search", async () => {
    mountLibrary(works, { ...libraryOf({ works, nextCursor: null, total: 2 }), entitiesPage: async (input) => input.query ? refused() : entitiesPage(input) });
    await flush();
    await openSegment("演员");
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "乙" } });
    await flush(250);
    expect(document.querySelector('[data-entity-id="1"]')).toBeNull();
    expect(screen.queryByText(/找到 \d/)).toBeNull();
    expect(screen.queryByText(EMPTY)).toBeNull();
    expect(retry()).toBeTruthy();
  });

  it("a failed sort keeps the rows and offers 重试", async () => {
    mountLibrary(works, { ...libraryOf({ works, nextCursor: null, total: 2 }), entitiesPage: async (input) => input.sort === "name" ? refused() : entitiesPage(input) });
    await flush();
    await openSegment("演员");
    fireEvent.click(document.querySelector(".mp-library-entity-tools .mp-sort-trigger, .mp-library-entity-tools .mp-sort-icon")!);
    fireEvent.click(await screen.findByText("按名称"));
    await flush();
    expect(document.querySelector('[data-entity-id="1"]')).not.toBeNull();
    expect(document.querySelector(".mp-error-state--inline")).not.toBeNull();
    expect(retry()).toBeTruthy();
  });

  it.each(kinds)("V11: a failed later page of %s keeps the rows and shows a line with 重试", async (label, kind) => {
    const second = deferred<LibraryEntityPage>();
    let laterReads = 0;
    mountLibrary(works, {
      ...libraryOf({ works, nextCursor: null, total: 2 }),
      entitiesPage: async (input) => {
        if (input.kind !== kind) return { items: [], nextCursor: null, total: 0 };
        if (!input.cursor) return { items: [libraryEntity(1, "第一", { kind })], nextCursor: "1", total: 2 };
        laterReads += 1;
        return laterReads === 1 ? refused() : second.promise;
      },
    });
    await flush();
    await openSegment(label);
    const panel = document.querySelector<HTMLElement>(".mp-library-panel")!;
    Object.defineProperty(panel, "clientHeight", { value: 100 });
    const scroll = async () => { fireEvent.scroll(panel); await flush(); };
    await scroll();
    expect(laterReads).toBe(1);
    expect(screen.getAllByText("第一").length).toBeGreaterThan(0);
    expect(screen.getByText(ENTITY_APPEND_ERROR)).toBeTruthy();
    // The line is the way on; a scroll step does not ask behind its back.
    await scroll();
    expect(laterReads).toBe(1);
    fireEvent.click(retry());
    await flush();
    expect(isPending(retry())).toBe(true);
    await answer(() => second.resolve({ items: [libraryEntity(2, "第二", { kind })], nextCursor: null, total: null }));
    expect(screen.getAllByText("第二").length).toBeGreaterThan(0);
    expect(screen.queryByText(ENTITY_APPEND_ERROR)).toBeNull();
  });
});

it("UI-68 the panels of 片单 end at the page, the other tabs keep the space for the floating ball", async () => {
  const removeStyles = addStylesheets("features/collections/collections-works.css", "features/library/library.css");
  mountLibrary(works, libraryOf({ works, nextCursor: null, total: 2 }));
  await flush();
  const page = () => getComputedStyle(document.querySelector(".mp-library-panel")!).paddingBottom;
  expect(page()).toBe("84px");
  await openSegment("片单");
  expect(page()).toBe("0px");
  await openSegment("作品");
  expect(page()).toBe("84px");
  removeStyles();
});

it("ui73_shares_table_without_a_list_role_gets_the_room_of_the_open_selection_bar", () => {
  const removeStyles = addStylesheets("components/styles/components/content.css");
  const view = render(
    <div>
      <div className="mp-content-scroll" data-testid="shares"><table className="mp-share-table" /></div>
      <div className="mp-content-scroll" data-testid="plain"><p /></div>
      <div className="mp-selection-bar" data-open="true" />
    </div>,
  );
  const room = (id: string) => getComputedStyle(view.getByTestId(id));
  try {
    expect(room("shares").paddingBottom).toMatch(/108px|40px.*56px.*12px/);
    expect(room("shares").scrollPaddingBottom).toBe(room("shares").paddingBottom);
    expect(room("plain").paddingBottom).not.toBe(room("shares").paddingBottom);
  } finally {
    removeStyles();
  }
});

it("ui73_open_selection_bar_extends_scroll_room_for_lists_and_library_wall", () => {
  const removeStyles = addStylesheets(
    "components/styles/components/content.css",
    "components/styles/components/selection-bar.css",
    "features/collections/collections-works.css",
    "features/library/library.css",
    "features/collections/collections.css",
  );
  try {
    const view = render(
      <div className="mp-shell">
        <div className="mp-content-scroll">
          <div role="listbox" />
        </div>
        <div className="mp-library-panel">
          <div role="listbox" />
        </div>
        <div className="mp-collections-content">
          <div role="listbox" />
        </div>
        <div className="mp-selection-bar" data-open="false" />
      </div>,
    );
    const scroller = view.container.querySelector<HTMLElement>(".mp-content-scroll")!;
    const library = view.container.querySelector<HTMLElement>(".mp-library-panel")!;
    const collections = view.container.querySelector<HTMLElement>(".mp-collections-content")!;
    const bar = view.container.querySelector<HTMLElement>(".mp-selection-bar")!;

    expect(getComputedStyle(bar).bottom).toBe("40px");
    expect(getComputedStyle(bar).height).toBe("56px");
    expect(getComputedStyle(scroller).paddingBottom).toBe("84px");
    expect(getComputedStyle(library).paddingBottom).toBe("84px");
    expect(getComputedStyle(collections).paddingBottom).toBe("84px");

    bar.setAttribute("data-open", "true");
    const clearance = getComputedStyle(scroller).paddingBottom;
    expect(clearance).not.toBe("84px");
    expect(getComputedStyle(library).paddingBottom).toBe(clearance);
    expect(getComputedStyle(collections).paddingBottom).toBe(clearance);
    expect(getComputedStyle(scroller).scrollPaddingBottom).toBe(clearance);
    expect(getComputedStyle(library).scrollPaddingBottom).toBe(clearance);
    // Bar bottom (40) + bar height (56) + shared gap (12) = 108 px.
    const matchPx = clearance === "108px" || (clearance.includes("40px") && clearance.includes("56px") && clearance.includes("12px"));
    expect(matchPx, `unexpected open-bar clearance: ${clearance}`).toBe(true);
    view.unmount();
  } finally {
    removeStyles();
  }
});
