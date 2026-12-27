// @vitest-environment jsdom
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LibraryPort, LibraryWork, LibraryWorkPage } from "../../src/domain/library";
import type { CollectionNode, CollectionsPort as Port } from "../../src/domain/collections";
import { useCollections } from "../../src/features/collections/hooks/useCollections";
import { useLibraryWorks } from "../../src/features/library/hooks/useLibraryWorks";

// The first page of a case is the snapshot of the next one: its rows would be there before the read.
beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.restoreAllMocks();
});

function work(id: string): LibraryWork {
  return {
    folderId: id, rootId: "root", state: "scraped", visible: true, code: `ABP-${id}`, manualCode: null,
    title: `作品 ${id}`, releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
  };
}

const FILTER = { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null };

function node(id: string): CollectionNode {
  return { collectionId: id, parentId: null, name: id, itemCount: 0, directItemCount: 0, createdAtMs: 1, updatedAtMs: 1 };
}

describe("LC-49 useLibraryWorks states", () => {
  it("first read failed with nothing to show records the error and recovers on retry", async () => {
    const pages: Array<() => Promise<LibraryWorkPage>> = [
      async () => { throw { code: "network_failed", retry: "manual" }; },
      async () => ({ works: [work("a")], nextCursor: null, total: 1 }),
    ];
    const worksPage = vi.fn(() => pages.shift()!());
    const port = { worksPage } as unknown as LibraryPort;
    const { result } = renderHook(() => useLibraryWorks(port, "s", "acct", FILTER, "added"));
    await waitFor(() => expect(result.current.error).toBeTruthy());
    expect(result.current.works).toEqual([]);
    expect(result.current.loaded).toBe(false);
    await act(async () => { await result.current.reload(); });
    expect(result.current.error).toBe("");
    expect(result.current.loaded).toBe(true);
    expect(result.current.works.map((item) => item.folderId)).toEqual(["a"]);
    expect(worksPage).toHaveBeenCalledTimes(2);
  });

  it("a reload failure keeps the rows on screen and records the error", async () => {
    let fail = false;
    const worksPage = vi.fn(async () => {
      if (fail) throw { code: "network_failed", retry: "manual" };
      return { works: [work("a")], nextCursor: null, total: 1 };
    });
    const port = { worksPage } as unknown as LibraryPort;
    const { result } = renderHook(() => useLibraryWorks(port, "s", "acct", FILTER, "added"));
    await waitFor(() => expect(result.current.works).toHaveLength(1));
    fail = true;
    await act(async () => { await result.current.reload(); });
    expect(result.current.works.map((item) => item.folderId)).toEqual(["a"]);
    expect(result.current.error).toBeTruthy();
    expect(result.current.loaded).toBe(true);
  });

  it("a later page failure keeps the rows and exposes the append error for a retry", async () => {
    let pageTwo = 0;
    const worksPage = vi.fn(async ({ cursor }: { cursor?: string | null }) => {
      if (!cursor) return { works: [work("a")], nextCursor: "c1", total: 2 };
      pageTwo += 1;
      if (pageTwo === 1) throw { code: "network_failed", retry: "manual" };
      return { works: [work("b")], nextCursor: null, total: null };
    });
    const port = { worksPage } as unknown as LibraryPort;
    const { result } = renderHook(() => useLibraryWorks(port, "s", "acct", FILTER, "added"));
    await waitFor(() => expect(result.current.works).toHaveLength(1));
    expect(result.current.nextCursor).toBe("c1");
    await act(async () => { await result.current.loadNext(); });
    expect(result.current.appendStatus).toBe("error");
    expect(result.current.works.map((item) => item.folderId)).toEqual(["a"]);
    expect(result.current.nextCursor).toBe("c1");
    expect(result.current.error).toBe("");
    await act(async () => { await result.current.loadNext(); });
    expect(result.current.appendStatus).not.toBe("error");
    expect(result.current.works.map((item) => item.folderId)).toEqual(["a", "b"]);
  });
});

describe("LC-49 useCollections read states", () => {
  it("stays not-read while the first tree answer is open, then shows the tree", async () => {
    let resolveTree: (value: CollectionNode[]) => void = () => {};
    const listTree = vi.fn(() => new Promise<CollectionNode[]>((resolve) => { resolveTree = resolve; }));
    const port = { listTree } as unknown as Port;
    const { result } = renderHook(() => useCollections(port, "s"));
    expect(result.current.treeLoaded).toBe(false);
    expect(result.current.treeError).toBeNull();
    expect(result.current.tree).toEqual([]);
    await act(async () => { resolveTree([node("c1")]); });
    await waitFor(() => expect(result.current.treeLoaded).toBe(true));
    expect(result.current.tree.map((item) => item.collectionId)).toEqual(["c1"]);
  });

  it("records a failed first read and recovers on retry", async () => {
    let attempts = 0;
    const listTree = vi.fn(async () => {
      attempts += 1;
      if (attempts === 1) throw { code: "network_failed", retry: "manual" };
      return [node("c1")];
    });
    const port = { listTree } as unknown as Port;
    const { result } = renderHook(() => useCollections(port, "s"));
    await waitFor(() => expect(result.current.treeError).toBeTruthy());
    expect(result.current.treeLoaded).toBe(false);
    await act(async () => { await result.current.refreshTree(); });
    expect(result.current.treeError).toBeNull();
    expect(result.current.treeLoaded).toBe(true);
    expect(result.current.tree.map((item) => item.collectionId)).toEqual(["c1"]);
  });

  it("keeps the last snapshot when a later read fails", async () => {
    let fail = false;
    const listTree = vi.fn(async () => {
      if (fail) throw { code: "network_failed", retry: "manual" };
      return [node("c1")];
    });
    const port = { listTree } as unknown as Port;
    const { result } = renderHook(() => useCollections(port, "s"));
    await waitFor(() => expect(result.current.tree).toHaveLength(1));
    fail = true;
    await act(async () => { await result.current.refreshTree().catch(() => undefined); });
    expect(result.current.tree.map((item) => item.collectionId)).toEqual(["c1"]);
    expect(result.current.treeError).toBeTruthy();
    expect(result.current.treeLoaded).toBe(true);
  });
});
