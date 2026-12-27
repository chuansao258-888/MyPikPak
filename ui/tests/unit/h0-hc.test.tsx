// @vitest-environment jsdom
import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { LibraryFacetFilter, LibraryEntity, LibraryPort, LibraryWork, LibraryWorkDetail } from "../../src/domain/library";
import { useLibraryWorks } from "../../src/features/library/hooks/useLibraryWorks";
import { useEntities } from "../../src/features/library/hooks/useEntities";
import { useFacets } from "../../src/features/library/hooks/useFacets";
import { BatchTagDialog } from "../../src/features/library/components/TagDialogs";

const session = "h0-hc-session";
const filter: LibraryFacetFilter = { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null };

const work = (id: number): LibraryWork => ({
  folderId: `work-${id}`, rootId: "root", state: "scraped", visible: true, code: `AB-${id}`,
  manualCode: null, title: `Work ${id}`, releaseDate: null, discoveredAtMs: id, hasSubtitle: false, subtitleCount: 0,
});

const entity = (id: number): LibraryEntity => ({
  entityId: id, kind: "actor", name: `Actor ${id}`, count: 1, avatarEntryId: null, recentFolderIds: [],
});

const detail = (folderId: string, tags: string[]): LibraryWorkDetail => ({
  folderId, code: null, manualCode: null, title: folderId, originalTitle: null, releaseDate: null,
  runtimeMin: null, rating: null, plot: null, source: null, state: "scraped",
  actors: [], directors: [], tags: tags.map((name) => ({ entityId: Number(folderId.replace(/^\D+/, "")) || 1, name, avatarEntryId: null })),
  series: null, studio: null, label: null,
});

beforeEach(() => localStorage.clear());

describe("H0 lane H-C backend perf consumers", () => {
  it("h0_l09_works_total_kept_on_later_pages", async () => {
    const port = {
      worksPage: vi.fn(async ({ cursor }: { cursor?: string | null }) => cursor
        ? { works: [work(2)], nextCursor: null, total: null }
        : { works: [work(1)], nextCursor: "1", total: 2 }),
    } as unknown as LibraryPort;
    const { result } = renderHook(() => useLibraryWorks(port, session, "h0-account", filter, "added"));
    await waitFor(() => expect(result.current.total).toBe(2));
    await act(async () => { await result.current.loadNext(); });
    expect(result.current.works).toHaveLength(2);
    expect(result.current.total).toBe(2);
  });

  it("h0_l28_entities_total_kept_on_later_pages", async () => {
    const port = {
      entitiesPage: vi.fn(async ({ cursor }: { cursor?: string | null }) => cursor
        ? { items: [entity(2)], nextCursor: null, total: null }
        : { items: [entity(1)], nextCursor: "1", total: 2 }),
    } as unknown as LibraryPort;
    const { result } = renderHook(() => useEntities(port, session, "actor", "count"));
    await waitFor(() => expect(result.current.total).toBe(2));
    await act(async () => { await result.current.loadNext(); });
    expect(result.current.items).toHaveLength(2);
    expect(result.current.total).toBe(2);
  });

  it("h0_l27_facets_fetch_only_open_picker", async () => {
    const port = { facets: vi.fn(async () => []) } as unknown as LibraryPort;
    const { rerender } = renderHook(
      ({ search }: { search: { kind: string | null; query: string } }) => useFacets(port, session, filter, search),
      { initialProps: { search: { kind: null as string | null, query: "" } } },
    );
    await act(async () => { await Promise.resolve(); });
    expect(port.facets).not.toHaveBeenCalled();
    rerender({ search: { kind: "actor", query: "" } });
    await waitFor(() => expect(port.facets).toHaveBeenCalledTimes(1));
    expect(port.facets).toHaveBeenCalledWith(expect.objectContaining({ kind: "actor" }));
    rerender({ search: { kind: "tag", query: "x" } });
    await waitFor(() => expect(port.facets).toHaveBeenCalledTimes(2));
    expect(port.facets).toHaveBeenLastCalledWith(expect.objectContaining({ kind: "tag", query: "x" }));
    rerender({ search: { kind: null, query: "" } });
    await act(async () => { await Promise.resolve(); });
    expect(port.facets).toHaveBeenCalledTimes(2);
  });

  it("h0_l27_facets_reload_coalesced", async () => {
    const port = { facets: vi.fn(async () => []) } as unknown as LibraryPort;
    const { result } = renderHook(() => useFacets(port, session, filter, { kind: "actor", query: "" }));
    await waitFor(() => expect(port.facets).toHaveBeenCalledTimes(1));
    act(() => { result.current.reload(); result.current.reload(); result.current.reload(); });
    await waitFor(() => expect(port.facets).toHaveBeenCalledTimes(2), { timeout: 2000 });
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 400)); });
    expect(port.facets).toHaveBeenCalledTimes(2);
  });

  it("h0_l31_batch_tag_details_uses_one_call", async () => {
    const port = {
      workDetails: vi.fn(async ({ folderIds }: { folderIds: string[] }) => folderIds.map((folderId) => detail(folderId, [`tag-${folderId}`]))),
      workDetail: vi.fn(async () => { throw new Error("workDetail must not be used"); }),
    } as unknown as LibraryPort;
    render(
      <BatchTagDialog
        open
        works={[{ folderId: "w1", name: "One" }, { folderId: "w2", name: "Two" }, { folderId: "w3", name: "Three" }]}
        port={port}
        sessionId={session}
        tagOptions={[]}
        originElement={null}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );
    await waitFor(() => expect(port.workDetails).toHaveBeenCalledTimes(1));
    expect(port.workDetails).toHaveBeenCalledWith(expect.objectContaining({ folderIds: ["w1", "w2", "w3"] }));
    expect(port.workDetail).not.toHaveBeenCalled();
    await screen.findByText("tag-w1");
    await screen.findByText("tag-w3");
  });
});
