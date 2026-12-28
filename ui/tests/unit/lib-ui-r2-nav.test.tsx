// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { LibraryPage } from "./support/scrapeJob";
import { LibraryWorkRoute } from "../../src/features/library/components/LibraryWorkRoute";
import { FacetBar } from "../../src/features/library/components/FacetBar";
import { LibraryTrail } from "../../src/features/library/components/LibraryTrail";
import { EntityHeader } from "../../src/features/library/components/EntityHeader";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import { CollectionPageHeader } from "../../src/features/collections/components/CollectionPageHeader";
import { useCollectionTrail } from "../../src/features/collections/hooks/useCollectionTrail";
import { EMPTY_LIBRARY_FILTER, useWorkRoute } from "../../src/features/library/hooks/useWorkRoute";
import type { ScrapeJob } from "../../src/features/library/scrapeJob";
import type { LibrarySegment } from "../../src/features/library/hooks/useLibraryPrefs";
import type {
  LibraryEntity, LibraryEntityRef, LibraryFacetFilter, LibraryImportSnapshot, LibraryPort, LibrarySort, LibraryWork, LibraryWorkDetail,
} from "../../src/domain/library";
import type { DriveEntry } from "../../src/domain/drive";
import { syntheticScrape } from "../../preview/scenarios/libraryScrape";
import { syntheticOrganize } from "../../preview/scenarios/libraryOrganize";

const SESSION = "session-r2";

const work = (id: string, overrides: Partial<LibraryWork> = {}): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true,
  code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`, releaseDate: null,
  discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0, ...overrides,
});

const entity = (kind: LibraryEntity["kind"], id: number, name: string, count = 1): LibraryEntity => ({
  entityId: id, kind, name, count, avatarEntryId: null, recentFolderIds: [],
});

const entityRef = (id: number, name: string): LibraryEntityRef => ({ entityId: id, name, avatarEntryId: null });

const SEGMENT_LABEL: Record<LibrarySegment, string> = {
  works: "作品", actors: "演员", series: "系列", studios: "厂商", tags: "标签", collections: "片单",
};

const libraryDetail = (overrides: Partial<LibraryWorkDetail> = {}): LibraryWorkDetail => ({
  folderId: "w1", code: "ABP-123", manualCode: null, title: "作品 w1", originalTitle: null,
  releaseDate: "2026-10-14", runtimeMin: 128, rating: 4.5, plot: "简介", source: "dmm", state: "scraped",
  actors: [entityRef(101, "桜井みお")], directors: [entityRef(701, "監督示例")], tags: [entityRef(501, "剧情")],
  series: entityRef(201, "夏の記憶"), studio: entityRef(301, "Moonlight"), label: entityRef(401, "Moonlight"),
  ...overrides,
});

afterEach(cleanup);
beforeEach(() => localStorage.clear());

/* --------------------------------------------------------------------------- */
/* Hook harness: a real navigation stack with switchable parent state.         */
/* --------------------------------------------------------------------------- */

interface HostBinding {
  api: ReturnType<typeof useWorkRoute> | null;
  setWorks: ((works: LibraryWork[]) => void) | null;
  setEntities: ((entities: LibraryEntity[]) => void) | null;
  setWorksComplete: ((complete: boolean) => void) | null;
  setEntitiesComplete: ((complete: boolean) => void) | null;
  state: (() => { segment: LibrarySegment; filter: LibraryFacetFilter; sort: LibrarySort; entityQuery: string }) | null;
}

function newBinding(): HostBinding {
  return { api: null, setWorks: null, setEntities: null, setWorksComplete: null, setEntitiesComplete: null, state: null };
}

function HookHost({ binding, initial }: {
  binding: HostBinding;
  initial: { works?: LibraryWork[]; entities?: LibraryEntity[]; segment?: LibrarySegment };
}) {
  const [segment, setSegment] = useState<LibrarySegment>(initial.segment ?? "works");
  const [sort, setSort] = useState<LibrarySort>("added");
  const [filter, setFilter] = useState<LibraryFacetFilter>(EMPTY_LIBRARY_FILTER);
  const [entityQuery, setEntityQuery] = useState("");
  const [, setSelectedIds] = useState<string[]>([]);
  const [works, setWorks] = useState<LibraryWork[]>(initial.works ?? []);
  const [entities, setEntities] = useState<LibraryEntity[]>(initial.entities ?? []);
  const [worksComplete, setWorksComplete] = useState(true);
  const [entitiesComplete, setEntitiesComplete] = useState(true);
  const api = useWorkRoute({
    active: true,
    segment, setSegment, sort, setSort, filter, setFilter, entityQuery, setEntityQuery, setSelectedIds,
    works, loading: false, worksComplete,
    knownEntities: entities,
    entitiesLoaded: true, entitiesComplete,
    scrapeOpen: false, cancelScrape: () => undefined,
    segmentLabel: (value) => SEGMENT_LABEL[value],
    workLabel: (folderId) => works.find((item) => item.folderId === folderId)?.title ?? folderId,
  });
  binding.api = api;
  binding.setWorks = (next) => act(() => setWorks(next));
  binding.setEntities = (next) => act(() => setEntities(next));
  binding.setWorksComplete = (complete) => act(() => setWorksComplete(complete));
  binding.setEntitiesComplete = (complete) => act(() => setEntitiesComplete(complete));
  binding.state = () => ({ segment, filter, sort, entityQuery });
  return (
    <div className="mp-library-panel" data-testid="hook-panel">
      <h1 className="mp-page-title">影库</h1>
      <div className="mp-work-heading"><h1>作品页标题</h1></div>
      <header className="mp-lib-entity-header"><h1>实体页标题</h1></header>
      {works.map((item) => <div key={item.folderId} className="mp-work-poster-card" data-work-id={item.folderId} />)}
    </div>
  );
}

function stubRect(node: Element, top: number) {
  node.getBoundingClientRect = () => ({ top, bottom: top + 40, left: 0, right: 100, width: 100, height: 40, x: 0, y: top, toJSON: () => ({}) }) as DOMRect;
}

function renderHookHost(initial: Parameters<typeof HookHost>[0]["initial"] = {}) {
  const binding = newBinding();
  const view = render(<HookHost binding={binding} initial={initial} />);
  return { binding, view, api: () => binding.api! };
}

/* --------------------------------------------------------------------------- */
/* LibraryPage harness (for the real panel: Esc, Alt+←, mouse-back, remount).  */
/* --------------------------------------------------------------------------- */

const driveEntry = (id: string, name: string): DriveEntry => ({ id, name, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false });

function makePort(works: LibraryWork[]): LibraryPort {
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
    entitiesPage: vi.fn(async () => ({ items: [] as LibraryEntity[], nextCursor: null, total: 0 })),
    workDetail: vi.fn(async ({ folderId }: { folderId: string }) => libraryDetail({ folderId })),
    workDetails: vi.fn(async () => []),
    tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })),
    tagRename: vi.fn(async () => ({ mergeRequired: null, affectedWorks: 0, opIds: [] })),
    tagDelete: vi.fn(async () => ({ affectedWorks: 0, opIds: [] })),
    syncNow: vi.fn(async () => undefined),
    onLibraryChanged: vi.fn(async () => () => undefined),
    setManualCode: vi.fn(async () => undefined),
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

const IDLE: LibraryImportSnapshot = { state: "idle", revision: 0, event: null, imported: false };

function pageProps(port: LibraryPort, sessionId = SESSION, extra: Record<string, unknown> = {}) {
  return {
    libraryPort: port,
    drivePort: { listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })) } as never,
    sessionId,
    accountKey: "account-r2",
    collectionsContent: () => null,
    onPublishFeedback: vi.fn(),
    importFolders: vi.fn(async () => undefined),
    importStatus: IDLE,
    onImportStateChange: vi.fn(),
    ...extra,
  };
}

async function openFirstWork(container: HTMLElement) {
  const title = await viWaitFor(() => container.querySelector<HTMLElement>(".mp-work-poster-wall .mp-work-poster-title"));
  fireEvent.doubleClick(title);
  await viWaitFor(() => container.querySelector(".mp-work-heading h1"));
}

async function viWaitFor<T>(read: () => T | null | undefined): Promise<T> {
  for (let attempt = 0; attempt < 50; attempt += 1) {
    const value = read();
    if (value) return value;
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
  }
  throw new Error("waitFor timed out");
}

/** Runs queued requestAnimationFrame callbacks inside act. */
async function flushFrame(callbacks: FrameRequestCallback[]) {
  const pending = callbacks.splice(0);
  await act(async () => { pending.forEach((callback) => callback(16)); });
}

/* --------------------------------------------------------------------------- */
/* LUR2-3 — metadata: code copy, plain date/runtime                            */
/* --------------------------------------------------------------------------- */

describe("LUR2-3 metadata", () => {
  it("lur2_3_code_copy_writes_clipboard_and_confirms", async () => {
    vi.useFakeTimers();
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    try {
      render(<MetadataSection detail={libraryDetail()} subtitleCount={0} subtitleNames={[]} thumbnailUrls={new Map()} tagOptions={[]}
        port={{ tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })) }} sessionId="s"
        onOpenEntity={vi.fn()} onOpenTag={vi.fn()} />);
      fireEvent.click(screen.getByRole("button", { name: "复制番号" }));
      // UX-01: the confirmation appears in the click's own frame.
      expect(screen.getByText("已复制")).toBeTruthy();
      await act(async () => { await Promise.resolve(); });
      expect(writeText).toHaveBeenCalledWith("ABP-123");
      act(() => { vi.advanceTimersByTime(1500); });
      expect(screen.queryByText("已复制")).toBeNull();
    } finally {
      vi.useRealTimers();
    }

    const failing = vi.fn(async () => { throw new Error("denied"); });
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: failing } });
    render(<MetadataSection detail={libraryDetail()} subtitleCount={0} subtitleNames={[]} thumbnailUrls={new Map()} tagOptions={[]}
      port={{ tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })) }} sessionId="s"
      onOpenEntity={vi.fn()} onOpenTag={vi.fn()} />);
    fireEvent.click(screen.getAllByRole("button", { name: "复制番号" }).at(-1)!);
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    expect(screen.getByText("复制失败")).toBeTruthy();
  });

  it("lur2_3_date_runtime_are_plain_text", () => {
    render(<MetadataSection detail={libraryDetail()} subtitleCount={0} subtitleNames={[]} thumbnailUrls={new Map()} tagOptions={[]}
      port={{ tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })) }} sessionId="s"
      onOpenEntity={vi.fn()} onOpenTag={vi.fn()} />);
    expect(screen.getByText("ABP-123").className).toContain("mp-lib-meta-plain");
    expect(screen.getByText("2026-10-14").className).toContain("mp-lib-meta-plain");
    expect(screen.getByText("128 分钟").className).toContain("mp-lib-meta-plain");
    expect(screen.queryByRole("button", { name: "ABP-123" })).toBeNull();
    expect(screen.queryByRole("button", { name: "2026-10-14" })).toBeNull();
    expect(screen.queryByRole("button", { name: "128 分钟" })).toBeNull();
    // LUR2-3: director/studio/label/series/actor/tag links stay links.
    expect(screen.getByRole("button", { name: "監督示例" })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "Moonlight" }).length).toBe(2);
    expect(screen.getByRole("button", { name: "夏の記憶" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "桜井みお" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "剧情" })).toBeTruthy();
  });
});

/* --------------------------------------------------------------------------- */
/* LUR2-4 — trail shapes                                                       */
/* --------------------------------------------------------------------------- */

describe("LUR2-4 trail", () => {
  it("lur2_4_trail_from_wall", () => {
    const { api } = renderHookHost({ works: [work("w1"), work("w2")] });
    act(() => api().openWork("w1"));
    expect(api().trail.map((crumb) => crumb.label)).toEqual(["影库", "作品 w1"]);
    expect(api().trail[1]?.current).toBe(true);
    const root = api().trail[0]!;
    expect(root.target).toEqual({ kind: "truncate", index: 0 });
    act(() => api().onTrail(root.target!));
    expect(api().selectedWork).toBeNull();
    expect(api().stack.at(-1)?.kind).toBe("wall");
  });

  it("lur2_4_trail_from_entity_each_crumb_distinct_target", () => {
    const series = entity("series", 201, "夏の記憶");
    const { api } = renderHookHost({ works: [work("w1")], entities: [series] });
    act(() => api().changeSegment("series"));
    act(() => api().openEntity(series));
    act(() => api().openWork("w1"));
    const crumbs = api().trail;
    expect(crumbs.map((crumb) => crumb.label)).toEqual(["影库", "系列", "夏の記憶", "作品 w1"]);
    const targets = crumbs.slice(0, 3).map((crumb) => crumb.target);
    // NAV-CR-9: 影库 truncates to the stack's root entry (index 0), not the nearest wall.
    expect(targets[0]).toEqual({ kind: "truncate", index: 0 });
    expect(targets[1]).toEqual({ kind: "truncate", index: 0 });
    expect(targets[2]).toEqual({ kind: "truncate", index: 1 });
    act(() => api().onTrail(crumbs[2]!.target!));
    expect(api().selectedWork).toBeNull();
    expect(api().entity?.entityId).toBe(201);
    expect(api().trail.map((crumb) => crumb.label)).toEqual(["影库", "系列", "夏の記憶"]);
    act(() => api().openWork("w1"));
    act(() => api().onTrail(api().trail[1]!.target!));
    expect(api().stack.at(-1)?.kind).toBe("segment");
    expect(api().stack.at(-1)?.segment).toBe("series");
    act(() => api().openWork("w1"));
    act(() => api().onTrail({ kind: "root" }));
    expect(api().stack.at(-1)?.kind).toBe("wall");
    expect(api().stack.at(-1)?.segment).toBe("works");
  });

  it("lur2_4_trail_from_collection", () => {
    const onLibraryRoot = vi.fn();
    const props = {
      tree: [{ collectionId: "c1", parentId: null, name: "旅行", itemCount: 0, directItemCount: 0, createdAtMs: 0, updatedAtMs: 0 }],
      activeId: "c1", view: "grid" as const, filter: "", sortField: "addedAt" as const, sortDirection: "desc" as const,
      includeDescendants: false, onView: vi.fn(), onFilter: vi.fn(), onSort: vi.fn(), onIncludeDescendants: vi.fn(),
      onSelect: vi.fn(), onOverview: vi.fn(), onBack: vi.fn(), trail: [{ id: "sub", name: "子目录" }], onTrail: vi.fn(),
      work: { id: "work-1", name: "作品一" }, workCount: 1,
    };
    render(<CollectionPageHeader {...props} hostedInLibrary onLibraryRoot={onLibraryRoot} />);
    const nav = screen.getByRole("navigation", { name: "片单路径" });
    expect(nav).toHaveTextContent("影库");
    expect(nav).toHaveTextContent("旅行");
    expect(nav).toHaveTextContent("子目录");
    expect(nav).toHaveTextContent("作品一");
    expect(nav.querySelector('[aria-current="page"]')?.textContent).toBe("作品一");
    fireEvent.click(screen.getByRole("button", { name: "影库首页" }));
    expect(onLibraryRoot).toHaveBeenCalledOnce();
  });

  it("ui78_the_path_row_starts_with_the_back_button_and_goes_back", () => {
    const onBack = vi.fn();
    const view = render(<><div className="mp-work-route-bar"><LibraryTrail crumbs={[{ id: "root", label: "影库", current: false, target: { kind: "root" } }, { id: "work-w1", label: "作品 w1", current: true, target: null }]} onSelect={vi.fn()} onBack={onBack} /></div><LibraryWorkRoute
      work={work("w1")}
      job={{ open: false, unfinished: [], busy: false, rows: [], works: [], error: "", cursor: null, overwrite: false, setOverwrite: vi.fn(), check: vi.fn(), eligible: () => false, selected: [], startPreview: vi.fn(async () => {}), chooseCandidate: vi.fn(async () => {}), cancelPreview: vi.fn(), commitSelected: vi.fn(async () => {}), retryOp: vi.fn(async () => {}), discardOp: vi.fn(async () => {}), refreshOps: vi.fn(async () => {}), retryAllOps: vi.fn(async () => {}), discardAllOps: vi.fn(async () => {}), progressRows: [], progressVisible: false, progressLabel: "", progressFailed: false, progressError: "" } as unknown as ScrapeJob}
      saveCode={async () => "ok" as const}
      metadataSection={null}
      folder={driveEntry("w1", "作品 w1")}
      detail={null}
      thumbnails={new Map()}
      onVisibleThumbnails={() => undefined}
      onPlay={() => undefined}
      onSetCover={() => undefined}
    /></>);
    const back = screen.getByRole("button", { name: "返回" });
    expect(view.container.querySelector(".mp-work-route-bar")?.firstElementChild).toBe(back);
    fireEvent.click(back);
    expect(onBack).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("navigation", { name: "面包屑" })).toHaveTextContent("影库");
    view.unmount();
    render(<><LibraryTrail crumbs={[{ id: "root", label: "影库", current: false, target: { kind: "root" } }, { id: "segment", label: "演员", current: true, target: null }]} onSelect={vi.fn()} onBack={onBack} /><EntityHeader entity={entity("actor", 101, "七瀬りん")} thumbnailUrls={new Map()} /></>);
    fireEvent.click(screen.getByRole("button", { name: "返回" }));
    expect(onBack).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("navigation", { name: "面包屑" })).toHaveTextContent("演员");
  });
});

/* --------------------------------------------------------------------------- */
/* LUR2-8 — stack behaviour                                                    */
/* --------------------------------------------------------------------------- */

describe("LUR2-8 navigation stack", () => {
  it("lur2_8_back_restores_previous_view_and_scroll", () => {
    const { api, view, binding } = renderHookHost({ works: [work("w1"), work("w2")] });
    stubRect(view.container.querySelector(".mp-library-panel")!, 20);
    stubRect(view.container.querySelector('[data-work-id="w1"]')!, 120);
    act(() => api().setFacetFilter({ ...EMPTY_LIBRARY_FILTER, state: "unscraped" }));
    act(() => api().openWork("w1"));
    expect(api().selectedWork).toBe("w1");
    act(() => api().goBack());
    expect(api().selectedWork).toBeNull();
    expect(binding.state!().filter.state).toBe("unscraped");
    // R4: the stack stores the row + offset, not a raw scrollTop.
    // LUB-CR-16: the anchor carries no entityId — the wall key is the folder id.
    expect(api().restoreAnchor).toEqual({ folderId: "w1", offsetPx: 100 });
    expect(api().trail).toEqual([]);
  });

  it("lur2_8_actor_from_series_work_then_back_returns_to_work", () => {
    const series = entity("series", 201, "夏の記憶");
    const actor = entity("actor", 101, "桜井みお");
    const { api } = renderHookHost({ works: [work("w1")], entities: [series, actor] });
    act(() => api().openEntity(series));
    act(() => api().openWork("w1"));
    act(() => api().openEntity(actor));
    expect(api().trail.map((crumb) => crumb.label)).toEqual(["影库", "演员", "桜井みお"]);
    expect(api().stack.at(-1)?.segment).toBe("actors");
    expect(api().entity?.entityId).toBe(101);
    act(() => api().goBack());
    expect(api().selectedWork).toBe("w1");
    expect(api().entity).toBeNull();
    expect(api().stack.at(-1)?.segment).toBe("series");
    act(() => api().goBack());
    expect(api().entity?.entityId).toBe(201);
  });

  it("lur2_8_tag_opens_tag_page_segment_stays_tags", () => {
    const tag = entity("tag", 501, "剧情");
    const { api } = renderHookHost({ works: [work("w1")], entities: [tag] });
    act(() => api().changeSegment("tags"));
    act(() => api().openTag({ entityId: 501, name: "剧情" }));
    expect(api().stack.at(-1)?.kind).toBe("entity");
    expect(api().stack.at(-1)?.segment).toBe("tags");
    expect(api().trail.map((crumb) => crumb.label)).toEqual(["影库", "标签", "剧情"]);
    act(() => api().goBack());
    expect(api().stack.at(-1)?.kind).toBe("segment");
    expect(api().stack.at(-1)?.segment).toBe("tags");
    // LUR2-8: from a work page the tag link opens the tag page, never the wall filter.
    act(() => api().changeSegment("works"));
    act(() => api().openWork("w1"));
    act(() => api().openTag({ entityId: 501, name: "剧情" }));
    expect(api().trail.map((crumb) => crumb.label)).toEqual(["影库", "标签", "剧情"]);
    act(() => api().goBack());
    expect(api().selectedWork).toBe("w1");
  });

  it("lur2_8_segment_click_resets_stack", () => {
    const series = entity("series", 201, "夏の記憶");
    const { api } = renderHookHost({ works: [work("w1")], entities: [series] });
    act(() => api().openEntity(series));
    act(() => api().openWork("w1"));
    expect(api().stack.length).toBe(3);
    act(() => api().changeSegment("actors"));
    expect(api().stack.length).toBe(1);
    expect(api().stack[0]?.kind).toBe("segment");
    expect(api().stack[0]?.segment).toBe("actors");
    expect(api().stack[0]?.filter).toEqual(EMPTY_LIBRARY_FILTER);
    expect(api().selectedWork).toBeNull();
    expect(api().entity).toBeNull();
  });

  it("lur2_8_route_focus_keeps_focus_that_moved_before_its_frame", async () => {
    const callbacks: FrameRequestCallback[] = [];
    const frame = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
      callbacks.push(callback);
      return callbacks.length;
    });
    try {
      await act(async () => { await new Promise((resolve) => setTimeout(resolve, 32)); });
      const { api, view } = renderHookHost({ works: [work("w1")], entities: [] });
      const workTitle = view.container.querySelector<HTMLElement>(".mp-work-heading h1")!;
      act(() => api().openWork("w1"));
      // The user moves focus (e.g. opens the work menu) before the route frame runs.
      const elsewhere = document.createElement("button");
      document.body.appendChild(elsewhere);
      elsewhere.focus();
      await flushFrame(callbacks);
      expect(document.activeElement).toBe(elsewhere);
      expect(document.activeElement).not.toBe(workTitle);
      elsewhere.remove();
    } finally {
      frame.mockRestore();
    }
  });

  it("lur2_8_focus_moves_to_destination_heading", async () => {
    const callbacks: FrameRequestCallback[] = [];
    const frame = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
      callbacks.push(callback);
      return callbacks.length;
    });
    try {
      // Drain real frames queued by earlier tests before installing the spy.
      await act(async () => { await new Promise((resolve) => setTimeout(resolve, 32)); });
      const actor = entity("actor", 101, "桜井みお");
      const { api, view } = renderHookHost({ works: [work("w1")], entities: [actor] });
      const pageTitle = view.container.querySelector<HTMLElement>(".mp-page-title")!;
      const workTitle = view.container.querySelector<HTMLElement>(".mp-work-heading h1")!;
      const entityTitle = view.container.querySelector<HTMLElement>(".mp-lib-entity-header h1")!;
      act(() => api().openWork("w1"));
      await flushFrame(callbacks);
      expect(document.activeElement).toBe(workTitle);
      act(() => api().openEntity(actor));
      await flushFrame(callbacks);
      expect(document.activeElement).toBe(entityTitle);
      act(() => api().goBack());
      await flushFrame(callbacks);
      expect(document.activeElement).toBe(workTitle);
      act(() => api().goBack());
      await flushFrame(callbacks);
      // LUB-CR-1: returning to a wall entry that has an anchor hands focus to
      // PosterWall (the card looked up by data-work-id), not the page title.
      expect(document.activeElement).not.toBe(pageTitle);
    } finally {
      frame.mockRestore();
    }
  });

  it("lur2_8_mouse_back_ignored_in_input_and_scrape_drawer", async () => {
    const port = makePort([work("w1")]);
    const worksPort = {
      workDetail: vi.fn(async () => ({ folderId: "w1", coverage: "complete", cover: null, totalSizeBytes: 0, videos: [], stills: [], subfolders: [], others: [], alsoIn: [] })),
      workSummaries: vi.fn(async () => []),
      setWorkCover: vi.fn(async () => ({ cover: null })),
    };
    const { container } = render(<LibraryPage {...pageProps(port, SESSION, { worksPort })} />);
    await openFirstWork(container);
    const panel = container.querySelector<HTMLElement>(".mp-library-panel")!;

    // Button 3 inside the manual-code input keeps the typed route state.
    const more = await viWaitFor(() => container.querySelector<HTMLElement>('button[aria-label="更多"]'));
    fireEvent.click(more);
    await screen.findByRole("menu", { name: "作品操作" });
    fireEvent.click(screen.getByRole("menuitem", { name: "手动填番号" }));
    const input = await viWaitFor(() => container.querySelector<HTMLInputElement>(".mp-library-code input"));
    const auxClick = (node: Element) =>
      fireEvent(node, new MouseEvent("auxclick", { bubbles: true, cancelable: true, button: 3 }));
    fireEvent.mouseDown(input, { button: 3 });
    auxClick(input);
    fireEvent.mouseUp(input, { button: 3 });
    expect(container.querySelector(".mp-work-heading")).toBeTruthy();

    // The default is suppressed so Chromium never runs its own history-back.
    expect(fireEvent.mouseDown(panel, { button: 3 })).toBe(false);
    expect(auxClick(panel)).toBe(false);

    // Button 3 inside the scrape drawer leaves the underlying route alone.
    fireEvent.click(more);
    await screen.findByRole("menu", { name: "作品操作" });
    fireEvent.click(screen.getByRole("menuitem", { name: "重新刮削" }));
    const drawer = await viWaitFor(() => document.querySelector<HTMLElement>(".mp-scrape-panel"));
    fireEvent.mouseUp(drawer, { button: 3 });
    expect(container.querySelector(".mp-work-heading")).toBeTruthy();
  });

  it("ui82_a_change_of_segment_puts_the_focus_on_the_scroller_of_the_wall", async () => {
    const collections = <section className="mp-collections-scroll" data-testid="own-scroller" />;
    const { container } = render(<LibraryPage {...pageProps(makePort([work("w1")]), SESSION, { collectionsContent: () => collections })} />);
    await viWaitFor(() => container.querySelector(".mp-work-poster-wall .mp-work-poster-title"));
    const segments = container.querySelector<HTMLElement>(".mp-library-sticky .mp-segmented")!;
    const choose = async (name: string) => {
      const button = [...segments.querySelectorAll("button")].find((item) => item.textContent === name)!;
      fireEvent.click(button);
      await act(async () => { await new Promise((resolve) => setTimeout(resolve, 40)); });
    };
    const wall = screen.getByRole("region", { name: "影库" });
    expect(wall).toBe(container.querySelector(".mp-library-panel"));
    await choose("演员");
    expect(wall).toHaveFocus();
    await choose("片单");
    expect(screen.getByTestId("own-scroller")).toHaveFocus();
    await choose("作品");
    expect(wall).toHaveFocus();
  });

  it("lur2_8_alt_left_and_mouse_back_pop", async () => {
    const port = makePort([work("w1")]);
    const worksPort = {
      workDetail: vi.fn(async () => ({ folderId: "w1", coverage: "complete", cover: null, totalSizeBytes: 0, videos: [], stills: [], subfolders: [], others: [], alsoIn: [] })),
      workSummaries: vi.fn(async () => []),
      setWorkCover: vi.fn(async () => ({ cover: null })),
    };
    const { container } = render(<LibraryPage {...pageProps(port, SESSION, { worksPort })} />);
    await openFirstWork(container);
    const panel = container.querySelector<HTMLElement>(".mp-library-panel")!;

    // R1: an open menu owns Esc; the page stays put.
    const more = await viWaitFor(() => container.querySelector<HTMLElement>('button[aria-label="更多"]'));
    fireEvent.click(more);
    await screen.findByRole("menu", { name: "作品操作" });
    fireEvent.keyDown(document.activeElement ?? window, { key: "Escape" });
    // Wait for the menu itself to close: the heading was already present before Esc,
    // so waiting on it raced the asynchronous menu close under CI load (run 24).
    await viWaitFor(() => document.querySelector('[role="menu"]') === null);
    expect(container.querySelector(".mp-work-heading")).toBeTruthy();

    // R15: Esc pops one level.
    fireEvent.keyDown(window, { key: "Escape" });
    await viWaitFor(() => container.querySelector(".mp-work-poster-wall"));
    expect(container.querySelector(".mp-work-heading")).toBeNull();

    await openFirstWork(container);
    fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    await viWaitFor(() => container.querySelector(".mp-work-poster-wall"));
    expect(container.querySelector(".mp-work-heading")).toBeNull();

    await openFirstWork(container);
    fireEvent.mouseUp(panel, { button: 3 });
    await viWaitFor(() => container.querySelector(".mp-work-poster-wall"));
    expect(container.querySelector(".mp-work-heading")).toBeNull();

    // A left-button mouseup is not a back trigger.
    await openFirstWork(container);
    fireEvent.mouseUp(panel, { button: 0 });
    expect(container.querySelector(".mp-work-heading")).toBeTruthy();
  });
});

/* --------------------------------------------------------------------------- */
/* R1 — collections history stays independent                                  */
/* --------------------------------------------------------------------------- */

describe("R1 history isolation", () => {
  it("lur2_r1_collections_back_unaffected", async () => {
    const pushState = vi.spyOn(window.history, "pushState");
    try {
      let collectionItems = -1;
      let openCollection: (() => void) | null = null;
      let backCollection: (() => void) | null = null;
      let api: ReturnType<typeof useWorkRoute> | null = null;
      function MixedHost() {
        const trail = useCollectionTrail("mixed-scope", null, undefined, () => undefined);
        const [, setSelectedIds] = useState<string[]>([]);
        const [filter, setFilter] = useState<LibraryFacetFilter>(EMPTY_LIBRARY_FILTER);
        const [segment, setSegment] = useState<LibrarySegment>("works");
        const [entityQuery, setEntityQuery] = useState("");
        api = useWorkRoute({
          active: true, segment, setSegment, sort: "added", setSort: () => undefined,
          filter, setFilter, entityQuery, setEntityQuery, setSelectedIds,
          works: [work("w1")], loading: false, worksComplete: true, knownEntities: [],
          entitiesLoaded: true, entitiesComplete: true,
          scrapeOpen: false, cancelScrape: () => undefined,
          segmentLabel: (value) => SEGMENT_LABEL[value], workLabel: (id) => id,
        });
        collectionItems = trail.items.length;
        openCollection = () => { void trail.open(driveEntry("entry-1", "条目"), async () => false); };
        backCollection = () => trail.back();
        return <div className="mp-library-panel"><div className="mp-work-poster-card" data-work-id="w1" /></div>;
      }
      render(<MixedHost />);
      await act(async () => { openCollection!(); await Promise.resolve(); });
      expect(collectionItems).toBe(1);
      const baseline = pushState.mock.calls.length;
      expect(baseline).toBe(1);
      const historyState = JSON.stringify(window.history.state);

      act(() => api!.openWork("w1"));
      act(() => api!.goBack());
      expect(api!.selectedWork).toBeNull();
      // R1: the library stack never writes browser history.
      expect(pushState.mock.calls.length).toBe(baseline);
      expect(JSON.stringify(window.history.state)).toBe(historyState);

      act(() => backCollection!());
      expect(collectionItems).toBe(0);
      expect(pushState.mock.calls.length).toBe(baseline);
    } finally {
      pushState.mockRestore();
    }
  });
});

/* --------------------------------------------------------------------------- */
/* R2 — the hosted collection path starts with 影库                            */
/* --------------------------------------------------------------------------- */

describe("R2 collection root", () => {
  it("lur2_r2_collection_path_has_library_root", () => {
    const onLibraryRoot = vi.fn();
    const props = {
      tree: [{ collectionId: "c1", parentId: null, name: "旅行", itemCount: 0, directItemCount: 0, createdAtMs: 0, updatedAtMs: 0 }],
      activeId: "c1", view: "grid" as const, filter: "", sortField: "addedAt" as const, sortDirection: "desc" as const,
      includeDescendants: false, onView: vi.fn(), onFilter: vi.fn(), onSort: vi.fn(), onIncludeDescendants: vi.fn(),
      onSelect: vi.fn(), onOverview: vi.fn(), onBack: vi.fn(), trail: [], onTrail: vi.fn(),
      work: null, workCount: 0,
    };
    render(<CollectionPageHeader {...props} hostedInLibrary onLibraryRoot={onLibraryRoot} />);
    const nav = screen.getByRole("navigation", { name: "片单路径" });
    const first = nav.querySelector("button");
    expect(first?.textContent).toBe("影库");
    expect(first?.getAttribute("aria-label")).toBe("影库首页");
    fireEvent.click(first!);
    expect(onLibraryRoot).toHaveBeenCalledOnce();
  });
});

/* --------------------------------------------------------------------------- */
/* R6 — kind → segment mapping (director keeps the incoming segment)           */
/* --------------------------------------------------------------------------- */

describe("R6 entity kind segments", () => {
  const cases: Array<[string, LibraryEntity, LibrarySegment, string]> = [
    ["lur2_r6_entity_kind_segment_actor", entity("actor", 101, "桜井みお"), "actors", "演员"],
    ["lur2_r6_entity_kind_segment_series", entity("series", 201, "夏の記憶"), "series", "系列"],
    ["lur2_r6_entity_kind_segment_studio", entity("studio", 301, "Moonlight"), "studios", "厂商"],
    ["lur2_r6_entity_kind_segment_label", entity("label", 401, "Moonlight"), "studios", "厂商"],
    ["lur2_r6_entity_kind_segment_tag", entity("tag", 501, "剧情"), "tags", "标签"],
  ];
  for (const [name, value, segment, label] of cases) {
    it(name, () => {
      const { api } = renderHookHost({ works: [work("w1")], entities: [value] });
      act(() => api().openEntity(value));
      expect(api().stack.at(-1)?.segment).toBe(segment);
      expect(api().trail.map((crumb) => crumb.label)).toEqual(["影库", label, value.name]);
      expect(api().trail[1]?.target?.kind).toBe("segment");
    });
  }

  it("lur2_r6_entity_kind_segment_director", () => {
    const director = entity("director", 701, "監督示例");
    const { api } = renderHookHost({ works: [work("w1")], entities: [director] });
    act(() => api().openEntity(director));
    // 导演 has no segment: the highlight stays 作品 and the 导演 level is not clickable.
    expect(api().stack.at(-1)?.segment).toBe("works");
    expect(api().trail.map((crumb) => crumb.label)).toEqual(["影库", "导演", "監督示例"]);
    expect(api().trail[1]?.target).toBeNull();
    const view = render(<EntityHeader entity={director} thumbnailUrls={new Map()} />);
    // R6: director/publisher pages never render the count row.
    expect(view.container.querySelector(".mp-lib-entity-header p")).toBeNull();
    view.unmount();
    const label = render(<EntityHeader entity={entity("label", 401, "Moonlight")} thumbnailUrls={new Map()} />);
    expect(label.container.querySelector(".mp-lib-entity-header p")).toBeNull();
  });
});

/* --------------------------------------------------------------------------- */
/* R8 — facet change on an entity page                                         */
/* --------------------------------------------------------------------------- */

describe("R8 entity facets", () => {
  function FacetPickerHost({ binding, actor }: { binding: HostBinding; actor: LibraryEntity }) {
    const [segment, setSegment] = useState<LibrarySegment>("actors");
    const [sort, setSort] = useState<LibrarySort>("added");
    const [filter, setFilter] = useState<LibraryFacetFilter>(EMPTY_LIBRARY_FILTER);
    const [entityQuery, setEntityQuery] = useState("");
    const [, setSelectedIds] = useState<string[]>([]);
    const api = useWorkRoute({
      active: true,
      segment, setSegment, sort, setSort, filter, setFilter, entityQuery, setEntityQuery, setSelectedIds,
      works: [], loading: false, worksComplete: true,
      knownEntities: [actor],
      entitiesLoaded: true, entitiesComplete: true,
      scrapeOpen: false, cancelScrape: () => undefined,
      segmentLabel: (value) => SEGMENT_LABEL[value],
      workLabel: (folderId) => folderId,
    });
    binding.api = api;
    binding.state = () => ({ segment, filter, sort, entityQuery });
    return (
      <div className="mp-library-panel" data-testid="facet-picker-panel">
        <FacetBar filter={filter} facets={{ tag: [{ entityId: 501, name: "单体作品", count: 1, avatarEntryId: null }] }}
          onChange={api.setFacetFilter} sort={sort} onSort={api.changeSort} total={1} unscraped={0} failed={0} subtitled={0} />
      </div>
    );
  }

  it("lur2_r8_facet_change_on_entity_page_replaces_top", () => {
    const actor = entity("actor", 101, "桜井みお");
    const binding = newBinding();
    render(<FacetPickerHost binding={binding} actor={actor} />);
    const api = () => binding.api!;
    act(() => api().openEntity(actor));
    expect(api().stack.map((entry) => entry.kind)).toEqual(["segment", "entity"]);
    fireEvent.click(screen.getByRole("button", { name: /^标签/ }));
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: /单体作品/ }));
    // R8/R13: the facet change keeps the entity and replaces the top entry.
    expect(api().stack.map((entry) => entry.kind)).toEqual(["segment", "entity"]);
    expect(api().stack.at(-1)?.filter.tagIds).toEqual([501]);
    expect(api().entity?.entityId).toBe(101);
    expect(screen.queryByRole("menu")).toBeNull();
    // Alt+← reaches goBack through the page panel (KBD-4; asserted on the whole page above).
    expect(api().canGoBack).toBe(true);
    act(() => api().goBack());
    expect(api().canGoBack).toBe(false);
    expect(api().stack.map((entry) => entry.kind)).toEqual(["segment"]);
    expect(binding.state!().segment).toBe("actors");
    expect(binding.state!().filter.tagIds).toEqual([]);
  });

  it("lur2_r8_facet_change_on_entity_page", () => {
    const actor = entity("actor", 101, "桜井みお");
    const { api } = renderHookHost({ works: [work("w1")], entities: [actor] });
    act(() => api().openEntity(actor));
    const depth = api().stack.length;
    act(() => api().setFacetFilter({ ...EMPTY_LIBRARY_FILTER, actorIds: [101], state: "unscraped" }));
    expect(api().stack.length).toBe(depth);
    expect(api().stack.at(-1)?.kind).toBe("entity");
    expect(api().stack.at(-1)?.filter.state).toBe("unscraped");
    expect(api().entity?.entityId).toBe(101);
    act(() => api().setFacetFilter({ ...EMPTY_LIBRARY_FILTER, state: "unscraped" }));
    expect(api().stack.length).toBe(depth);
    expect(api().stack.at(-1)?.kind).toBe("wall");
    expect(api().stack.at(-1)?.segment).toBe("works");
    expect(api().stack.at(-1)?.filter.state).toBe("unscraped");
    expect(api().entity).toBeNull();
    expect(api().stack.at(-1)?.filter.actorIds).toEqual([]);
  });
});

describe("Review ui11/ui12 F3: a new list has no place to go back to", () => {
  it.each([
    ["changeSort", (api: ReturnType<typeof useWorkRoute>) => api.changeSort("code")],
    ["setFacetFilter", (api: ReturnType<typeof useWorkRoute>) => api.setFacetFilter({ ...EMPTY_LIBRARY_FILTER, state: "unscraped" })],
  ] as const)("%s drops the anchor of the work opened last", (_name, change) => {
    const { api } = renderHookHost({ works: [work("w1")] });
    act(() => api().openWork("w1"));
    act(() => api().goBack());
    expect(api().restoreAnchor?.folderId).toBe("w1");
    act(() => change(api()));
    expect(api().restoreAnchor).toBeNull();
  });
});

/* --------------------------------------------------------------------------- */
/* R13 — stack rules                                                          */
/* --------------------------------------------------------------------------- */

describe("R13 stack rules", () => {
  it("lur2_r13_stale_intermediate_skipped", () => {
    const actor = entity("actor", 101, "桜井みお");
    const { api, binding } = renderHookHost({ works: [work("w1")], entities: [actor] });
    act(() => api().openEntity(actor));
    act(() => api().openWork("w1"));
    expect(api().stack.length).toBe(3);
    // R13: the intermediate entity disappeared while the work page was open.
    binding.setEntities!([]);
    act(() => api().goBack());
    expect(api().stack.length).toBe(1);
    expect(api().selectedWork).toBeNull();
    expect(api().entity).toBeNull();
    expect(api().notice).toBe("返回时跳过了已不存在的条目");
  });

  it("lur2_r13_partial_entity_list_not_stale", () => {
    const actor = entity("actor", 101, "桜井みお");
    const { api, binding } = renderHookHost({ works: [work("w1")], entities: [actor] });
    act(() => api().openEntity(actor));
    act(() => api().openWork("w1"));
    // NAV-CR-1: a paginated first page cannot prove the actor gone.
    binding.setEntities!([]);
    binding.setEntitiesComplete!(false);
    act(() => api().goBack());
    expect(api().entity?.entityId).toBe(101);
    expect(api().notice).toBe("");
  });

  it("lur2_r13_label_entity_not_stale", () => {
    const label = entity("label", 401, "Moonlight");
    const studio = entity("studio", 301, "Moonlight Films");
    const { api } = renderHookHost({ works: [work("w1")], entities: [studio] });
    act(() => api().openEntity(label));
    act(() => api().openWork("w1"));
    // NAV-CR-1: the studios listing only carries kind:"studio" rows, so a label
    // can never be proven absent from it.
    act(() => api().goBack());
    expect(api().entity?.kind).toBe("label");
    expect(api().entity?.entityId).toBe(401);
    expect(api().notice).toBe("");
  });

  it("lur2_r13_stale_work_entry_skipped_only_when_complete", () => {
    const actor = entity("actor", 101, "桜井みお");
    const { api, binding } = renderHookHost({ works: [work("w1"), work("w2")], entities: [actor] });
    act(() => api().setFacetFilter({ ...EMPTY_LIBRARY_FILTER, actorIds: [101] }));
    act(() => api().openWork("w1"));
    act(() => api().openEntity(actor));
    binding.setWorks!([work("w2")]);
    binding.setWorksComplete!(false);
    act(() => api().goBack());
    // NAV-CR-1: a paginated wall is not authoritative — the work level is kept.
    expect(api().selectedWork).toBe("w1");
    expect(api().notice).toBe("");
    act(() => api().openEntity(actor));
    binding.setWorksComplete!(true);
    act(() => api().goBack());
    expect(api().stack.at(-1)?.kind).toBe("wall");
    expect(api().notice).toBe("返回时跳过了已不存在的条目");
  });

  it("lur2_r7_entity_count_omitted_until_listing_knows_it", () => {
    const { api, binding } = renderHookHost({ works: [work("w1")] });
    act(() => api().openEntityRef("series", { entityId: 201, name: "夏の記憶", avatarEntryId: null }));
    expect(api().entity?.name).toBe("夏の記憶");
    // NAV-CR-7: an entity opened from metadata has no count until it is listed.
    expect(api().entityCount).toBeNull();
    const header = render(<EntityHeader entity={{ entityId: 201, kind: "series", name: "夏の記憶", count: 0, avatarEntryId: null, recentFolderIds: [] }}
      count={null} thumbnailUrls={new Map()} />);
    expect(header.container.querySelector(".mp-lib-entity-header p")).toBeNull();
    header.unmount();
    binding.setEntities!([entity("series", 201, "夏の記憶", 9)]);
    expect(api().entityCount).toBe(9);
    // NAV-CR-7: the stack entry takes the loaded row.
    expect(api().entity?.count).toBe(9);
  });

  it("lur2_r9_root_crumb_returns_to_unfiltered_root", () => {
    const actor = entity("actor", 101, "桜井みお");
    const { api } = renderHookHost({ works: [work("w1")], entities: [actor] });
    act(() => api().openEntity(actor));
    // R8 demotion leaves a filtered wall on top of the stack.
    act(() => api().setFacetFilter({ ...EMPTY_LIBRARY_FILTER, state: "unscraped" }));
    act(() => api().openWork("w1"));
    const root = api().trail[0]!;
    // NAV-CR-9: 影库 is the stack's root entry, not the demoted filtered wall.
    expect(root.target).toEqual({ kind: "truncate", index: 0 });
    act(() => api().onTrail(root.target!));
    expect(api().stack.at(-1)?.kind).toBe("wall");
    expect(api().stack.at(-1)?.filter).toEqual(EMPTY_LIBRARY_FILTER);
  });

  it("lur2_r13_account_switch_resets_stack", async () => {
    const port = makePort([work("w1")]);
    const { container, rerender } = render(<LibraryPage {...pageProps(port)} />);
    await openFirstWork(container);
    expect(container.querySelector(".mp-work-heading")).toBeTruthy();
    rerender(<LibraryPage {...pageProps(port, "session-r2-b")} />);
    await viWaitFor(() => container.querySelector(".mp-work-poster-wall"));
    expect(container.querySelector(".mp-work-heading")).toBeNull();
    expect(container.querySelector(".mp-page-title")?.textContent).toBe("影库");
  });

  it("lur2_r13_query_restored_on_back", () => {
    const actor = entity("actor", 101, "桜井みお");
    const { api, binding } = renderHookHost({ works: [work("w1")], entities: [actor], segment: "actors" });
    act(() => api().changeEntityQuery("桜"));
    expect(binding.state!().entityQuery).toBe("桜");
    act(() => api().openEntity(actor));
    expect(binding.state!().entityQuery).toBe("");
    act(() => api().goBack());
    expect(binding.state!().entityQuery).toBe("桜");
    expect(api().stack.at(-1)?.entityQuery).toBe("桜");
    expect(api().stack.at(-1)?.kind).toBe("segment");
  });
});
