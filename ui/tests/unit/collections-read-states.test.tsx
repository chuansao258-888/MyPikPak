// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, renderHook, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { useCollections } from "../../src/features/collections/hooks/useCollections";
import type { CollectionItem, CollectionNode, CollectionsPort } from "../../src/domain/collections";
import type { CollectionWorksPort } from "../../src/domain/collectionWorks";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { doc, drivePort, folder } from "./stage-i-behavior-helpers";
import { addStylesheets } from "./stylesheet-helpers";

const S = "s";
const EMPTY_LIST = "这个片单还是空的";
const NO_LISTS = "还没有本地片单";
const REFRESH_FAILED = "刷新片单失败，请重试。";
const REMOVE_FAILED = "移出失败，请重试";
const refused = { code: "network_failed", retry: "manual" };

const flush = (ms = 0) => act(async () => { await new Promise((resolve) => { setTimeout(resolve, ms); }); });
const retry = () => screen.getByRole("button", { name: "重试" });
const isPending = (button: HTMLElement) => button.getAttribute("aria-busy") === "true" || (button as HTMLButtonElement).disabled;
const meta = () => document.querySelector(".mp-cinema-meta")?.textContent ?? "";
const errorState = () => document.querySelector(".mp-collections-content > .mp-empty-region.mp-error-state");
const loadingState = () => document.querySelector(".mp-collections-content > .mp-empty-region > .mp-loading-state");

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

/** Two lists: 甲 with one file, 乙 without. */
async function openPage(lists = ["甲", "乙"], { worksPort, items }: { worksPort?: CollectionWorksPort; items?: CollectionsPort["listItems"] } = {}) {
  const { port } = createSyntheticCollections(() => "account", (_account, id) => id === doc.id ? doc : null);
  for (const name of lists) {
    const list = await port.create({ expectedSessionId: S, name });
    if (name === "甲") await port.setMemberships({ expectedSessionId: S, entryIds: [doc.id], addCollectionIds: [list.collectionId], removeCollectionIds: [] });
  }
  const listTree = vi.spyOn(port, "listTree");
  const listItems = vi.spyOn(port, "listItems");
  if (items) listItems.mockImplementation(items);
  render(<CollectionsPage port={port} sessionId={S} drivePort={drivePort()} worksPort={worksPort} onPublishFeedback={() => {}} />);
  await flush();
  const openList = async (name: string) => {
    fireEvent.click(within(screen.getByRole("tree", { name: "片单树" })).getByRole("button", { name }));
    await flush();
  };
  return { port, listTree, listItems, openList };
}
const refresh = async () => { fireEvent.click(screen.getByRole("button", { name: "刷新" })); await flush(); };

beforeEach(() => localStorage.clear());
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe("Review UI-B U4: a list says empty only after its own answer", () => {
  it("shows the loading state while the list is read and its text after the answer", async () => {
    const { listItems, openList } = await openPage();
    const answer = deferred<CollectionItem[]>();
    listItems.mockImplementation(() => answer.promise);
    await openList("乙");
    expect(screen.queryByText(EMPTY_LIST)).toBeNull();
    expect(meta()).toBe("");
    await flush(200);
    expect(loadingState()).not.toBeNull();
    await act(async () => { answer.resolve([]); });
    await flush();
    expect(screen.getByText(EMPTY_LIST)).toBeTruthy();
    expect(meta()).toBe("0 项");
  });

  it("shows the error with 重试 when the list could not be read, never the empty text or a number", async () => {
    const { listItems, openList } = await openPage();
    listItems.mockRejectedValue(refused);
    await openList("甲");
    expect(errorState()).not.toBeNull();
    expect(screen.queryByText(EMPTY_LIST)).toBeNull();
    expect(meta()).toBe("");
    const again = deferred<CollectionItem[]>();
    const items = [{ entryId: doc.id, addedAtMs: 1, entry: doc }] as unknown as CollectionItem[];
    listItems.mockImplementation(() => again.promise);
    fireEvent.click(retry());
    await flush();
    expect(errorState()).not.toBeNull();
    expect(isPending(retry())).toBe(true);
    await act(async () => { again.resolve(items); });
    await flush();
    expect(errorState()).toBeNull();
    expect(screen.getByRole("option", { name: new RegExp(doc.name) })).toBeTruthy();
    expect(meta()).toBe("1 项");
  });

  it("the rows of one list are never those of the next one, not for one frame", async () => {
    const rows = [{ entryId: doc.id, addedAtMs: 1, entry: doc }] as unknown as CollectionItem[];
    const node = (id: string) => ({ collectionId: id, parentId: null, name: id, itemCount: 0, directItemCount: 0, createdAtMs: 1, updatedAtMs: 1 }) as CollectionNode;
    const port = {
      listTree: async () => [node("a"), node("b")],
      listItems: async ({ collectionId }: { collectionId: string }) => collectionId === "a" ? rows : new Promise(() => undefined),
    } as unknown as CollectionsPort;
    const frames: string[] = [];
    const { result } = renderHook(() => {
      const value = useCollections(port, S);
      frames.push(`${value.activeId}:${value.items.length}:${value.itemsLoaded}`);
      return value;
    });
    await flush();
    act(() => result.current.setActiveId("a"));
    await flush();
    expect(result.current.items).toHaveLength(1);
    act(() => result.current.setActiveId("b"));
    await flush();
    expect(frames.filter((frame) => frame.startsWith("b:"))).not.toContain("b:1:true");
    expect(new Set(frames.filter((frame) => frame.startsWith("b:")))).toEqual(new Set(["b:0:false"]));
  });
});

it("G5 reading, failure and no lists at all stand in the same place, right in the page", async () => {
  const answer = deferred<CollectionNode[]>();
  const { port } = createSyntheticCollections(() => "account", () => null);
  vi.spyOn(port, "listTree").mockImplementationOnce(() => answer.promise);
  render(<CollectionsPage port={port} sessionId={S} drivePort={drivePort()} onPublishFeedback={() => {}} />);
  await flush(200);
  expect(loadingState()).not.toBeNull();
  await act(async () => { answer.reject(refused); });
  expect(errorState()).not.toBeNull();
  fireEvent.click(retry());
  await flush();
  expect(screen.getByText(NO_LISTS).closest(".mp-empty-region")?.parentElement).toBe(document.querySelector(".mp-collections-content"));
});

describe("Review UI-B V7: a folder inside a list", () => {
  it("shows a number only after the folder was read", async () => {
    const { port } = createSyntheticCollections(() => "account", (_account, id) => id === folder.id ? folder : null);
    const list = await port.create({ expectedSessionId: S, name: "甲" });
    await port.setMemberships({ expectedSessionId: S, entryIds: [folder.id], addCollectionIds: [list.collectionId], removeCollectionIds: [] });
    const page = (loadStatus: string, entries: (typeof doc)[] = []) => <CollectionsPage port={port} sessionId={S} drivePort={drivePort(undefined, [folder])} onPublishFeedback={() => {}}
      folderListing={{ entries, loadStatus, paginationStatus: "idle", onNavigate: () => {}, pageRef: { current: null }, tailRef: { current: null } }} />;
    const { rerender } = render(page("loading"));
    await flush();
    fireEvent.click(within(screen.getByRole("tree", { name: "片单树" })).getByRole("button", { name: "甲" }));
    await flush();
    expect(meta()).toBe("1 项");
    fireEvent.doubleClick(screen.getByRole("option", { name: new RegExp(folder.name) }));
    await flush();
    expect(document.querySelector(".mp-cinema-title")?.textContent).toContain(folder.name);
    expect(meta()).toBe("");
    rerender(page("error"));
    expect(meta()).toBe("");
    rerender(page("ready", [doc]));
    expect(meta()).toContain("1");
    rerender(page("empty"));
    expect(meta()).toContain("0");
  });
});

describe("Review UI-B U5 and U7: 重试 with rows on screen", () => {
  it("the notice stays with a pending button until the lists have answered", async () => {
    const { listTree } = await openPage();
    listTree.mockRejectedValueOnce(refused);
    await refresh();
    expect(screen.getByText(REFRESH_FAILED)).toBeTruthy();
    expect(screen.getAllByText("甲").length).toBeGreaterThan(0);
    const again = deferred<CollectionNode[]>();
    listTree.mockImplementationOnce(() => again.promise);
    fireEvent.click(retry());
    await flush();
    expect(screen.getByText(REFRESH_FAILED)).toBeTruthy();
    expect(isPending(retry())).toBe(true);
    await act(async () => { again.reject(refused); });
    await flush();
    expect(isPending(retry())).toBe(false);
    fireEvent.click(retry());
    await flush();
    expect(screen.queryByText(REFRESH_FAILED)).toBeNull();
  });

  it("the rows of an open list stay when its refresh fails, and 重试 reads them again", async () => {
    const { listItems, openList } = await openPage();
    await openList("甲");
    listItems.mockRejectedValueOnce(refused);
    await refresh();
    expect(screen.getByRole("option", { name: new RegExp(doc.name) })).toBeTruthy();
    expect(screen.getByText(REFRESH_FAILED)).toBeTruthy();
    fireEvent.click(retry());
    await flush();
    expect(screen.queryByText(REFRESH_FAILED)).toBeNull();
  });

  it("the overview names a number of works only when the works were read", async () => {
    const worksPort = { workSummaries: vi.fn(async () => []), workDetail: vi.fn(), setWorkCover: vi.fn() } as unknown as CollectionWorksPort;
    const { listItems } = await openPage(["甲"], { worksPort, items: async () => { throw refused; } });
    expect(meta()).toBe("1 个片单");
    listItems.mockImplementation(async () => []);
    await refresh();
    expect(meta()).toBe("1 个片单，0 部作品");
  });
});

describe("Review UI-B U11: failures of the list tree", () => {
  const tree = [{ collectionId: "a", parentId: null, name: "a", itemCount: 0, directItemCount: 0, createdAtMs: 1, updatedAtMs: 1 }] as CollectionNode[];

  it("an older read that fails after a newer one has succeeded leaves no error", async () => {
    const reads = [deferred<CollectionNode[]>(), deferred<CollectionNode[]>()];
    let next = 0;
    const port = { listTree: () => reads[next++]!.promise } as unknown as CollectionsPort;
    const { result } = renderHook(() => useCollections(port, S));
    act(() => { void Promise.resolve(result.current.refreshTree()).catch(() => undefined); });
    await act(async () => { reads[1]!.resolve(tree); });
    await act(async () => { reads[0]!.reject(refused); });
    await flush();
    expect(result.current.treeError).toBeNull();
    expect(result.current.treeLoading).toBe(false);
    expect(result.current.tree).toHaveLength(1);
  });

  it("an older answer does not bring back a list that a newer read no longer has", async () => {
    const reads = [deferred<CollectionNode[]>(), deferred<CollectionNode[]>()];
    let next = 0;
    const port = { listTree: () => reads[next++]!.promise } as unknown as CollectionsPort;
    const { result } = renderHook(() => useCollections(port, S));
    act(() => { void Promise.resolve(result.current.refreshTree()).catch(() => undefined); });
    await act(async () => { reads[1]!.resolve([]); });
    await act(async () => { reads[0]!.resolve(tree); });
    await flush();
    expect(result.current.tree).toHaveLength(0);
  });

  it("an account without lists shows a failed 刷新 as well", async () => {
    const { listTree } = await openPage([]);
    expect(screen.getByText(NO_LISTS)).toBeTruthy();
    listTree.mockRejectedValueOnce(refused);
    await refresh();
    expect(screen.getByText(REFRESH_FAILED)).toBeTruthy();
    fireEvent.click(retry());
    await flush();
    expect(screen.queryByText(REFRESH_FAILED)).toBeNull();
    expect(screen.getByText(NO_LISTS)).toBeTruthy();
  });

  it("a removal that worked is not called failed when only the lists could not be read, and 重试 clears it", async () => {
    const { listTree, openList } = await openPage();
    await openList("甲");
    fireEvent.click(screen.getByRole("option", { name: new RegExp(doc.name) }));
    listTree.mockRejectedValueOnce(refused);
    fireEvent.click(screen.getByRole("button", { name: "移出片单" }));
    await flush();
    expect(screen.queryByText(REMOVE_FAILED)).toBeNull();
    expect(screen.getByText(REFRESH_FAILED)).toBeTruthy();
    expect(screen.queryByRole("option", { name: new RegExp(doc.name) })).toBeNull();
    fireEvent.click(retry());
    await flush();
    expect(screen.queryByText(REFRESH_FAILED)).toBeNull();
    expect(document.querySelector(".mp-collections-content .mp-inline-notice")).toBeNull();
  });
});

it("UI-68 the scrolled content of a list keeps the space for the floating ball, an empty list stays centred", async () => {
  const removeStyles = addStylesheets("features/collections/collections-works.css", "features/collections/collections.css");
  const { openList } = await openPage();
  const content = () => getComputedStyle(document.querySelector(".mp-collections-content")!).paddingBottom;
  // The overview has cards up to the last row too.
  expect(content()).toBe("84px");
  await openList("甲");
  expect(content()).toBe("84px");
  // A list hides its overflow: pressed together it would lose its last rows and the panel would not scroll.
  expect(getComputedStyle(screen.getByRole("option").closest(".mp-collections-content > *")!).flexShrink).toBe("0");
  await openList("乙");
  expect(content()).toBe("22px"); // The padding of the panel at the 1024 px of the test window.
  removeStyles();
});
