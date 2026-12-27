// @vitest-environment jsdom
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { LibraryEntity, LibraryPort, LibraryWork } from "../../src/domain/library";
import { importFoldersToLibrary } from "../../src/app/WorkspacePages/libraryImport";
import { libraryImportTotals } from "../../src/features/library/state/importTotals";
import { getLibraryImportSnapshot, publishLibraryChanged, setLibraryImportState, useLibraryImportStatus } from "../../src/app/WorkspacePages/libraryImportStatus";
import { useLibraryWorks } from "../../src/features/library/hooks/useLibraryWorks";
import { useEntities } from "../../src/features/library/hooks/useEntities";
import { useFacets } from "../../src/features/library/hooks/useFacets";
import { LibraryImportStatus } from "../../src/features/library/components/LibraryImportStatus";
import { FolderPickerContext } from "../../src/components/FolderPickerDialog";
import { LibraryRootsDialog } from "../../src/features/library/components/LibraryRootsDialog";
import { useLibraryPrefs } from "../../src/features/library/hooks/useLibraryPrefs";
import { filterLibraryWorks } from "../../src/features/library/domain/facetQuery";
import type { LibraryFacetFilter } from "../../src/domain/library";

const session = "lib-fix-b-session";
const filter: LibraryFacetFilter = { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null };
const work = (id: number): LibraryWork => ({ folderId: `work-${id}`, rootId: "root", state: "scraped", visible: true, code: `AB-${id}`, manualCode: null, title: `Work ${id}`, releaseDate: null, discoveredAtMs: id, hasSubtitle: false, subtitleCount: 0 });
const entity = (id: number): LibraryEntity => ({ entityId: id, kind: "actor", name: `Actor ${id}`, count: 1, avatarEntryId: null, recentFolderIds: [] });

function fakePort(overrides: Partial<LibraryPort> = {}) {
  return {
    rootsImport: vi.fn(async () => ({ added: 1, merged: 0, alreadyIn: 0 })),
    syncNow: vi.fn(async () => undefined),
    worksPage: vi.fn(async () => ({ works: [], nextCursor: null, total: 0 })),
    entitiesPage: vi.fn(async () => ({ items: [], nextCursor: null, total: 0 })),
    facets: vi.fn(async () => []),
    ...overrides,
  } as unknown as LibraryPort;
}

beforeEach(() => setLibraryImportState(session, "idle"));

describe("library front-end data flow (LIB-B26/LIB-B27)", () => {
  it("lib_b27_single_import_path", async () => {
    const port = fakePort();
    const dispatch = vi.fn();
    await importFoldersToLibrary({ libraryPort: port, sessionId: session, onPublishFeedback: vi.fn(), dispatch }, ["folder"]);
    expect(port.rootsImport).toHaveBeenCalledOnce();
    expect(port.syncNow).not.toHaveBeenCalled();
    expect(getLibraryImportSnapshot(session).state).toBe("indexing");
    expect(dispatch).toHaveBeenCalledWith(expect.objectContaining({ type: expect.stringContaining("library-roots-optimistic") }));
  });

  it("lib_b27_indexing_status_until_changed_event", () => {
    setLibraryImportState(session, "indexing");
    expect(getLibraryImportSnapshot(session).state).toBe("indexing");
    publishLibraryChanged(session, { sessionId: session, outcome: "ok", discovered: 1, added: 1, rowsWritten: 1 });
    expect(getLibraryImportSnapshot(session).state).toBe("idle");
  });

  it("lib_b27_files_import_while_library_unmounted", async () => {
    await importFoldersToLibrary({ libraryPort: fakePort(), sessionId: session, onPublishFeedback: vi.fn() }, ["from-files"]);
    const { result } = renderHook(() => useLibraryImportStatus(session));
    expect(result.current.state).toBe("indexing");
    act(() => { publishLibraryChanged(session, { sessionId: session, outcome: "ok", discovered: 1, added: 1, rowsWritten: 1 }); });
    await waitFor(() => expect(result.current.state).toBe("idle"));
  });

  it("lib_b27_failed_sync_shows_retry", () => {
    const retry = vi.fn();
    render(<LibraryImportStatus state="failed" onRetry={retry} />);
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(retry).toHaveBeenCalledOnce();
    expect(screen.getByRole("alert").textContent).toContain("导入影库文件夹失败");
  });

  it("lib_b27_ignores_other_session_event", () => {
    setLibraryImportState(session, "indexing");
    expect(publishLibraryChanged(session, { sessionId: "another-session", outcome: "ok", discovered: 0, added: 0, rowsWritten: 0 })).toBe(false);
    expect(getLibraryImportSnapshot(session).state).toBe("indexing");
  });

  it("lib_b27_counts_from_backend_totals", async () => {
    const port = fakePort({ worksPage: vi.fn(async (input) => ({ works: input.filter.state ? [] : [], nextCursor: null, total: input.filter.state === "unscraped" ? 17 : 925 })) });
    await expect(libraryImportTotals(port, session, "added")).resolves.toEqual({ works: 925, unscraped: 17 });
    expect(port.worksPage).toHaveBeenNthCalledWith(1, expect.objectContaining({ limit: 1, filter: expect.objectContaining({ state: null }) }));
    expect(port.worksPage).toHaveBeenNthCalledWith(2, expect.objectContaining({ limit: 1, filter: expect.objectContaining({ state: "unscraped" }) }));
  });

  it("lib_b27_no_code_state_is_not_unscraped", () => {
    const unscraped = { ...work(1), state: "unscraped" as const };
    const noCode = { ...work(2), state: "noCode" as const };
    expect(filterLibraryWorks([unscraped, noCode], { ...filter, state: "unscraped" })).toEqual([unscraped]);
  });

  it("lib_b27_drive_not_found_message", async () => {
    const feedback = vi.fn();
    await importFoldersToLibrary({ libraryPort: fakePort({ rootsImport: vi.fn(async () => { throw { code: "DriveNotFound" }; }) }), sessionId: session, onPublishFeedback: feedback }, ["folder"]);
    expect(feedback).toHaveBeenCalledWith("所选文件夹还没进入本地索引，请稍后重试", "alert");
  });

  it("F09 deep library search cannot select an existing root during membership lookup", async () => {
    const deep = { id: "deep", name: "深层相册", kind: "folder" as const, category: "folder" as const,
      sizeBytes: null, modifiedAt: null, starred: false, parentId: "child", locationLabel: "上层 / 子层" };
    const searchFolderPage = vi.fn(async () => ({
      items: [deep, { ...deep, id: "existing", name: "深层已有相册" }], nextCursor: null,
    }));
    const confirm = vi.fn();
    let settleMembership!: (ids: string[]) => void;
    const membership = new Promise<string[]>((resolve) => { settleMembership = resolve; });
    render(<FolderPickerContext.Provider value={{
      labels: { searchPlaceholder: "", searchLabel: "", searchEmptyLabel: "", blockedTargetLabel: "" },
      searchFolderPage,
    }}>
      <LibraryRootsDialog open sessionId={session} accountKey="deep-search"
        listDirectory={vi.fn(async () => ({ items: [], nextCursor: null }))}
        libraryPort={fakePort({ rootsContains: vi.fn(() => membership), rootsMergeCount: vi.fn(async () => 0) })}
        onClose={vi.fn()} onConfirm={confirm} />
    </FolderPickerContext.Provider>);
    fireEvent.change(screen.getByRole("searchbox", { name: "搜索云盘文件或文件夹" }), { target: { value: "深层" } });
    const existing = await screen.findByRole("option", { name: /深层已有相册/ });
    fireEvent.click(existing);
    expect(screen.getByRole("button", { name: "导入" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "选择 深层已有相册" })).toBeDisabled();
    await act(async () => settleMembership(["existing"]));
    expect(await screen.findByRole("button", { name: "深层已有相册 已在影库中" })).toBeDisabled();
    fireEvent.click(await screen.findByRole("button", { name: "选择 深层相册" }));
    fireEvent.click(screen.getByRole("button", { name: "导入" }));
    expect(confirm).toHaveBeenCalledWith(["deep"]);
    expect(searchFolderPage).toHaveBeenCalledWith(expect.objectContaining({ keyword: "深层", expectedSessionId: session }));
  });

  it("lib_b27_merge_count_debounced_single_call", async () => {
    const mergeCount = vi.fn(async () => 3);
    const port = fakePort({ rootsContains: vi.fn(async () => []), rootsMergeCount: mergeCount });
    const listDirectory = vi.fn(async () => ({ items: [{ id: "folder", name: "Folder", kind: "folder" as const, category: "folder" as const, sizeBytes: null, modifiedAt: null, starred: false }], nextCursor: null }));
    render(<LibraryRootsDialog open sessionId={session} accountKey="merge-test" listDirectory={listDirectory} libraryPort={port} onClose={vi.fn()} onConfirm={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "选择 Folder" }));
    await waitFor(() => expect(mergeCount).toHaveBeenCalledOnce(), { timeout: 1000 });
    expect(mergeCount).toHaveBeenCalledWith({ expectedSessionId: session, folderIds: ["folder"] });
    expect(listDirectory.mock.calls.length).toBeGreaterThan(0);
  });

  it("lib_b26_wall_loads_next_page_near_end", async () => {
    const first = Array.from({ length: 96 }, (_, index) => work(index));
    const port = fakePort({ worksPage: vi.fn(async ({ cursor }) => cursor ? { works: [work(96)], nextCursor: null, total: 97 } : { works: first, nextCursor: "cursor-1", total: 97 }) });
    const { result } = renderHook(() => useLibraryWorks(port, session, "lib-b26-wall", filter, "added"));
    await waitFor(() => expect(result.current.works).toHaveLength(96));
    act(() => result.current.onVisible(90, 95));
    await waitFor(() => expect(result.current.works).toHaveLength(97));
    expect(port.worksPage).toHaveBeenNthCalledWith(2, expect.objectContaining({ cursor: "cursor-1", limit: 96 }));
  });

  it("lib_b26_snapshot_keeps_first_page_only", async () => {
    const port = fakePort({ worksPage: vi.fn(async ({ cursor }) => cursor ? { works: [work(96)], nextCursor: null, total: 97 } : { works: Array.from({ length: 96 }, (_, index) => work(index)), nextCursor: "cursor-1", total: 97 }) });
    const { result } = renderHook(() => useLibraryWorks(port, session, "lib-b26-snapshot", filter, "added"));
    await waitFor(() => expect(result.current.works).toHaveLength(96));
    act(() => result.current.onVisible(90, 95));
    await waitFor(() => expect(result.current.works).toHaveLength(97));
    const cached = JSON.parse(localStorage.getItem("mypikpak:library:works:lib-b26-snapshot") ?? "[]") as LibraryWork[];
    expect(cached).toHaveLength(96);
  });

  it("lib_b26_entities_paginate_on_scroll", async () => {
    const port = fakePort({ entitiesPage: vi.fn(async ({ cursor }) => cursor ? { items: [entity(201)], nextCursor: null, total: 201 } : { items: Array.from({ length: 200 }, (_, index) => entity(index + 1)), nextCursor: "200", total: 201 }) });
    const { result } = renderHook(() => useEntities(port, session, "actor", "count"));
    await waitFor(() => expect(result.current.items).toHaveLength(200));
    await act(async () => { await result.current.loadNext(); });
    expect(result.current.items).toHaveLength(201);
    expect(port.entitiesPage).toHaveBeenNthCalledWith(2, expect.objectContaining({ cursor: "200", limit: 200 }));
  });

  it("lib_b26_entity_search_queries_backend", async () => {
    const port = fakePort({ entitiesPage: vi.fn(async () => ({ items: [entity(1)], nextCursor: null, total: 1 })) });
    const { result } = renderHook(() => useEntities(port, session, "actor", "count"));
    act(() => result.current.setQuery("alice"));
    await waitFor(() => expect(port.entitiesPage).toHaveBeenLastCalledWith(expect.objectContaining({ query: "alice" })), { timeout: 1000 });
  });

  it("lib_b26_facet_picker_queries_backend", async () => {
    const port = fakePort();
    const { rerender } = renderHook(({ query }) => useFacets(port, session, filter, { kind: "actor", query }), { initialProps: { query: "Alice" } });
    await waitFor(() => expect(port.facets).toHaveBeenCalledWith(expect.objectContaining({ kind: "actor", query: "Alice" })));
    rerender({ query: "Alice" });
  });

  it("lib_b28_sort_persists_per_account", async () => {
    const { result, rerender } = renderHook(({ account }) => useLibraryPrefs(account), { initialProps: { account: "sort-pref-account" } });
    act(() => result.current.setSort("title"));
    await waitFor(() => expect(localStorage.getItem("mypikpak:library:prefs:sort-pref-account:sort")).toBe("title"));
    rerender({ account: "sort-pref-account" });
    expect(result.current.sort).toBe("title");
  });
});
