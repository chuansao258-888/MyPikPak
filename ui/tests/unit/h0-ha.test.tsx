// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LibraryPage } from "../../src/features/library/LibraryPage";
import { LibraryHeader } from "../../src/features/library/components/LibraryHeader";
import { EntityHeader } from "../../src/features/library/components/EntityHeader";
import { ScrapeProgress as ScrapeProgressView } from "../../src/features/library/components/ScrapeProgress";
import { ActorGrid } from "../../src/features/library/components/ActorGrid";
import { EntityCardGrid } from "../../src/features/library/components/EntityCardGrid";
import { LibraryWorkRoute } from "../../src/features/library/components/LibraryWorkRoute";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import { Shelf, continueShelfWorks, shelfIsPrefix } from "../../src/features/library/components/Shelf";
import { useScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import type { ScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import { buildCardDetails } from "../../src/features/library/domain/cardDetails";
import { PosterCard } from "../../src/components/works/PosterCard";
import { syntheticScrape } from "../../preview/scenarios/libraryScrape";
import type { WorkDetail, WorkSummary } from "../../src/components/works/types";
import type {
  LibraryChanged, LibraryEntity, LibraryImportSnapshot, LibraryPort, LibraryWork, LibraryWorkDetail,
} from "../../src/domain/library";
import type { DriveEntry } from "../../src/domain/drive";

const SESSION = "session-h0";
const ACCOUNT = "account-h0";
const EMPTY_PAGE = { works: [] as LibraryWork[], nextCursor: null, total: 0 };

const work = (id: string, overrides: Partial<LibraryWork> = {}): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true,
  code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`, releaseDate: null,
  discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0, ...overrides,
});

const driveEntry = (id: string, name: string, category: DriveEntry["category"] = "folder"): DriveEntry => ({
  id, name, kind: category === "folder" ? "folder" : "file", category,
  sizeBytes: null, modifiedAt: null, starred: false,
});

const actor = (id: number, name: string, count = 5): LibraryEntity => ({
  entityId: id, kind: "actor", name, count, avatarEntryId: null, recentFolderIds: [],
});

function makePort(overrides: Partial<LibraryPort> = {}): LibraryPort {
  return {
    ...syntheticScrape(() => [], (session) => session),
    rootsList: vi.fn(async () => []),
    rootsImport: vi.fn(async () => ({ added: 1, merged: 0, alreadyIn: 0 })),
    rootsMergeCount: vi.fn(async () => 0),
    rootRemove: vi.fn(async () => undefined),
    rootsContains: vi.fn(async () => [] as string[]),
    worksPage: vi.fn(async () => ({ ...EMPTY_PAGE })),
    facets: vi.fn(async () => []),
    entitiesPage: vi.fn(async () => ({ items: [] as LibraryEntity[], nextCursor: null, total: 0 })),
    workDetail: vi.fn(async () => { throw new Error("not_found"); }),
    tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })),
    tagRename: vi.fn(async () => ({ mergeRequired: null, affectedWorks: 0, opIds: [] })),
    tagDelete: vi.fn(async () => ({ affectedWorks: 0, opIds: [] })),
    syncNow: vi.fn(async () => undefined),
    onLibraryChanged: vi.fn(async () => () => undefined),
    setManualCode: vi.fn(async () => undefined),
    ...overrides,
  } as LibraryPort;
}

const drivePort = {
  listDirectory: vi.fn(async () => ({ items: [driveEntry("folder-new", "新作品文件夹")], nextCursor: null })),
};

const IDLE: LibraryImportSnapshot = { state: "idle", revision: 0, event: null, imported: false };

function pageProps(port: LibraryPort, importStatus: LibraryImportSnapshot = IDLE, extra: Record<string, unknown> = {}) {
  return {
    libraryPort: port,
    drivePort: drivePort as never,
    sessionId: SESSION,
    accountKey: ACCOUNT,
    collectionsContent: () => null,
    onPublishFeedback: vi.fn(),
    importFolders: vi.fn(async () => undefined),
    importStatus,
    onImportStateChange: vi.fn(),
    ...extra,
  };
}

beforeEach(() => {
  localStorage.clear();
});
afterEach(cleanup);

function ruleBody(css: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return [...css.matchAll(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`, "g"))].map((match) => match[1] ?? "").join("\n");
}

describe("H0 lane H-A fixes", () => {
  it("h0_l01_progress_label_reflects_failures", async () => {
    const ops = [{ opId: "op-1", folderId: "lib-work-1", step: "failed" as const, error: "quota_exceeded" }];
    const port = {
      onScrapeProgress: vi.fn(async () => () => undefined),
      onWriteProgress: vi.fn(async () => () => undefined),
      writeOpsList: vi.fn(async () => ops.map((op) => ({ ...op }))),
      writeRetry: vi.fn(async () => undefined),
      writeDiscard: vi.fn(async () => undefined),
      scrapeCancel: vi.fn(async () => undefined),
    } as unknown as LibraryPort;
    function Harness() {
      const job = useScrapeJob(port, SESSION, () => Promise.resolve(), [work("lib-work-1")]);
      return <ScrapeProgressView job={job} />;
    }
    render(<Harness />);
    const button = await screen.findByRole("button", { name: "写入未完成 1" });
    expect(screen.queryByRole("button", { name: /刮削中/ })).toBeNull();
    fireEvent.click(button);
    const panel = screen.getByRole("dialog", { name: "刮削进度" });
    expect(panel).toHaveTextContent("失败");
    fireEvent.click(screen.getByRole("button", { name: "全部放弃" }));
    await waitFor(() => expect(port.writeDiscard).toHaveBeenCalledWith({ expectedSessionId: SESSION, opId: "op-1" }));
  });

  it("h0_l01_interrupted_write_offers_retry_and_discard", async () => {
    const ops = [{ opId: "op-2", folderId: "lib-work-2", step: "upload" as const, error: null }];
    const port = {
      onScrapeProgress: vi.fn(async () => () => undefined),
      onWriteProgress: vi.fn(async () => () => undefined),
      writeOpsList: vi.fn(async () => ops.map((op) => ({ ...op }))),
      writeRetry: vi.fn(async () => undefined),
      writeDiscard: vi.fn(async () => undefined),
      scrapeCancel: vi.fn(async () => undefined),
    } as unknown as LibraryPort;
    function Harness() {
      const job = useScrapeJob(port, SESSION, () => Promise.resolve(), [work("lib-work-2")]);
      return <ScrapeProgressView job={job} />;
    }
    render(<Harness />);
    fireEvent.click(await screen.findByRole("button", { name: "写入未完成 1" }));
    const panel = screen.getByRole("dialog", { name: "刮削进度" });
    expect(panel.querySelector('li[data-state="writing"]')).toHaveTextContent("写回中");
    const row = panel.querySelector('li[data-state="writing"]')!;
    expect(row.querySelectorAll("button")).toHaveLength(2);
    fireEvent.click(row.querySelector("button")!);
    await waitFor(() => expect(port.writeRetry).toHaveBeenCalledWith({ expectedSessionId: SESSION, opId: "op-2" }));
    fireEvent.click(screen.getByRole("button", { name: "全部重试" }));
    await waitFor(() => expect(port.writeRetry).toHaveBeenCalledTimes(2));
  });

  it("h0_l03_compact_scrape_all_collapses_to_icon", () => {
    const props = { meta: "40 部作品", segment: "works" as const, onSegment: vi.fn(), onManage: vi.fn(), manageExpanded: false, onScrapeAll: vi.fn() };
    const originalWidth = window.innerWidth;
    try {
      Object.defineProperty(window, "innerWidth", { configurable: true, value: 980 });
      const narrow = render(<LibraryHeader {...props} />);
      const compact = screen.getByRole("button", { name: "刮削全部未刮削" });
      expect(compact.className).toContain("mp-icon-button");
      expect(compact.className).not.toContain("mp-btn--secondary");
      narrow.unmount();

      Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
      render(<LibraryHeader {...props} />);
      const wide = screen.getByRole("button", { name: "刮削全部未刮削" });
      expect(wide.className).toContain("mp-btn--secondary");
      expect(wide.textContent).toBe("刮削全部未刮削");
    } finally {
      Object.defineProperty(window, "innerWidth", { configurable: true, value: originalWidth });
    }
  });

  it("h0_l04_filter_row_precedes_shelves_and_is_pinned", async () => {
    const works = [work("w1"), work("w2")];
    const port = makePort({
      rootsList: vi.fn(async () => [{ rootId: "root", contentKind: "jav" as const, addedAtMs: 1 }]),
      worksPage: vi.fn(async () => ({ works, nextCursor: null, total: works.length })),
    });
    const view = render(<LibraryPage {...pageProps(port)} />);
    const facets = await waitFor(() => {
      const node = view.container.querySelector(".mp-library-facets");
      expect(node).toBeTruthy();
      return node!;
    });
    const shelves = view.container.querySelector(".mp-library-shelves")!;
    expect(shelves).toBeTruthy();
    expect(Boolean(facets.compareDocumentPosition(shelves) & Node.DOCUMENT_POSITION_FOLLOWING)).toBe(true);
    expect(view.container.querySelector(".mp-library-sticky")?.contains(facets)).toBe(true);
  });

  it("h0_l05_continue_shelf_hides_prefix_and_shows_progress", () => {
    const resume: WorkSummary = {
      folderId: "w1", coverage: "complete", isWork: true, videoCount: 1, imageCount: 0,
      subtitleCount: 0, countsTruncated: false, cover: null, firstVideoId: "video-1",
      resume: { entryId: "video-1", positionMs: 30, durationMs: 100, updatedAtMs: 1_766_000_000_000 },
    };
    const idle: WorkSummary = { ...resume, folderId: "w2", resume: null };
    expect(continueShelfWorks([work("w1"), work("w2")], { w1: resume, w2: idle }).map((item) => item.folderId)).toEqual(["w1"]);
    expect(shelfIsPrefix(["w1", "w2"], ["w1", "w2", "w3"])).toBe(true);
    expect(shelfIsPrefix(["w2"], ["w1", "w2"])).toBe(false);
    expect(shelfIsPrefix([], ["w1"])).toBe(false);

    const view = render(<Shelf title="继续观看" works={[work("w1")]} summaries={{ w1: resume }} onOpen={vi.fn()} />);
    expect(view.container.querySelector(".mp-work-progress")).toBeTruthy();
  });

  it("h0_l11_header_meta_follows_the_segment", async () => {
    const actors = Array.from({ length: 12 }, (_, index) => actor(101 + index, `演员${index}`));
    const port = makePort({
      rootsList: vi.fn(async () => [{ rootId: "root", contentKind: "jav" as const, addedAtMs: 1 }]),
      worksPage: vi.fn(async () => ({ works: [work("w1")], nextCursor: null, total: 40 })),
      entitiesPage: vi.fn(async () => ({ items: actors, nextCursor: null, total: actors.length })),
    });
    const worksView = render(<LibraryPage {...pageProps(port)} />);
    await waitFor(() => expect(worksView.container.querySelector(".mp-page-meta")?.textContent).toBe("40 部作品"));
    worksView.unmount();

    localStorage.setItem("mypikpak:library:prefs:" + ACCOUNT, "actors");
    const actorsView = render(<LibraryPage {...pageProps(port)} />);
    await waitFor(() => expect(actorsView.container.querySelector(".mp-page-meta")?.textContent).toBe("12 位演员"));
    actorsView.unmount();

    localStorage.setItem("mypikpak:library:prefs:" + ACCOUNT, "collections");
    const collectionsView = render(<LibraryPage {...pageProps(port)} />);
    // LUR2-10/CONS-R15: the count row stays in place with an &nbsp; placeholder.
    await waitFor(() => expect(collectionsView.container.querySelector(".mp-page-meta")?.textContent).toBe("\u00a0"));
  });

  it("h0_l12_entity_breadcrumb_labels_the_back_control", () => {
    // LUR2-4/R15: the chevron is gone; the trail names each level and the
    // current one is an aria-current span.
    render(<EntityHeader entity={actor(101, "七瀬りん")} thumbnailUrls={new Map()}
      trail={[
        { id: "root", label: "影库", current: false, target: { kind: "root" } },
        { id: "segment", label: "演员", current: true, target: null },
      ]}
      onTrail={vi.fn()} />);
    const nav = screen.getByRole("navigation", { name: "面包屑" });
    expect(nav).toHaveTextContent("影库");
    expect(nav).toHaveTextContent("演员");
    expect(nav.querySelector('[aria-current="page"]')?.textContent).toBe("演员");
    expect(screen.queryByRole("button", { name: "返回演员" })).toBeNull();
  });

  it("h0_l14_menu_item_names_its_action", async () => {
    const ops = [{ opId: "op-1", folderId: "lib-work-1", step: "failed" as const, error: "quota_exceeded" }];
    const port = makePort({
      writeOpsList: vi.fn(async () => ops.map((op) => ({ ...op }))),
      worksPage: vi.fn(async () => ({ works: [work("lib-work-1")], nextCursor: null, total: 1 })),
    });
    render(<LibraryPage {...pageProps(port)} />);
    await screen.findByRole("button", { name: "写入未完成 1" });
    fireEvent.click(screen.getByRole("button", { name: "管理影库文件夹" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "查看未完成的写入（1）" }));
    expect(await screen.findByRole("dialog", { name: "刮削进度" })).toBeTruthy();
  });

  it("h0_l22_discovery_notice_only_on_change", async () => {
    let unscraped = 6;
    const feedback = vi.fn();
    const port = makePort({
      worksPage: vi.fn(async ({ filter }: { filter: { state: string | null } }) => ({
        works: [] as LibraryWork[], nextCursor: null, total: filter.state === "unscraped" ? unscraped : 40,
      })),
    });
    const event: LibraryChanged = { sessionId: SESSION, outcome: "ok", discovered: 40, added: 2, rowsWritten: 40 };
    const view = render(<LibraryPage {...pageProps(port, IDLE, { onPublishFeedback: feedback })} />);
    view.rerender(<LibraryPage {...pageProps(port, { state: "idle", revision: 1, event, imported: true }, { onPublishFeedback: feedback })} />);
    await waitFor(() => expect(feedback).toHaveBeenCalledTimes(1));
    expect(feedback).toHaveBeenLastCalledWith("发现 40 部作品，6 部未刮削", "check");

    view.rerender(<LibraryPage {...pageProps(port, { state: "idle", revision: 2, event, imported: true }, { onPublishFeedback: feedback })} />);
    await act(async () => { await Promise.resolve(); });
    expect(feedback).toHaveBeenCalledTimes(1);

    unscraped = 5;
    view.rerender(<LibraryPage {...pageProps(port, { state: "idle", revision: 3, event, imported: true }, { onPublishFeedback: feedback })} />);
    await waitFor(() => expect(feedback).toHaveBeenCalledTimes(2));
    expect(feedback).toHaveBeenLastCalledWith("发现 40 部作品，5 部未刮削", "check");
  });

  it("h0_l29_card_details_is_single_pass_and_card_is_memoised", () => {
    const entries = [driveEntry("w1", "文件夹名")];
    Object.defineProperty(entries, "find", {
      configurable: true,
      value: () => { throw new Error("buildCardDetails must not run a linear find per work"); },
    });
    const summary: WorkSummary = {
      folderId: "w1", coverage: "complete", isWork: true, videoCount: 2, imageCount: 0,
      subtitleCount: 1, countsTruncated: false, cover: null, firstVideoId: null, resume: null,
    };
    const details = buildCardDetails([work("w1", { code: null })], entries, { w1: summary });
    expect(details.w1?.displayTitle).toBe("作品 w1");
    expect(details.w1?.displayMeta).toBe("无番号 · 2 个视频");
    expect((PosterCard as unknown as { $$typeof: symbol }).$$typeof).toBe(Symbol.for("react.memo"));
  });

  it("h0_l30_entity_grids_render_only_the_visible_rows", () => {
    const actors = Array.from({ length: 300 }, (_, index) => actor(1000 + index, `演员${index}`));
    const actorView = render(<ActorGrid items={actors} thumbnailUrls={new Map()} onOpen={vi.fn()} />);
    const actorCount = actorView.container.querySelectorAll(".mp-lib-actor").length;
    expect(actorCount).toBeGreaterThan(0);
    expect(actorCount).toBeLessThan(actors.length);
    actorView.unmount();

    const entities: LibraryEntity[] = Array.from({ length: 300 }, (_, index) => ({
      entityId: 2000 + index, kind: "series", name: `系列${index}`, count: 3, avatarEntryId: null, recentFolderIds: [],
    }));
    const entityView = render(<EntityCardGrid items={entities} coverFor={() => undefined} onOpen={vi.fn()} />);
    const entityCount = entityView.container.querySelectorAll(".mp-lib-entity-card").length;
    expect(entityCount).toBeGreaterThan(0);
    expect(entityCount).toBeLessThan(entities.length);
  });

  it("h0_l32_set_cover_is_optimistic_and_rolls_back", async () => {
    const still = driveEntry("still-1", "剧照.jpg", "image");
    const detail: WorkDetail = {
      folderId: "w1", coverage: "complete",
      cover: { entryId: "cover-1", modifiedAt: null, source: "manual" },
      totalSizeBytes: 1, videos: [], stills: [still], subfolders: [], others: [], alsoIn: [],
    };
    const libraryDetail: LibraryWorkDetail = {
      folderId: "w1", code: "ABP-1", manualCode: null, title: "作品 w1", originalTitle: null,
      releaseDate: null, runtimeMin: null, rating: null, plot: null, source: null, state: "scraped",
      actors: [], directors: [], tags: [], series: null, studio: null, label: null,
    };
    let rejectCover: (error: Error) => void = () => {};
    const pendingCover = new Promise<{ cover: null }>((_resolve, reject) => { rejectCover = reject; });
    const worksPort = {
      workSummaries: vi.fn(async () => [] as WorkSummary[]),
      workDetail: vi.fn(async () => detail),
      setWorkCover: vi.fn(() => pendingCover),
    };
    const port = makePort({
      rootsList: vi.fn(async () => [{ rootId: "root", contentKind: "jav" as const, addedAtMs: 1 }]),
      worksPage: vi.fn(async () => ({ works: [work("w1")], nextCursor: null, total: 1 })),
      workDetail: vi.fn(async () => libraryDetail),
    });
    render(<LibraryPage {...pageProps(port, IDLE, { worksPort })} />);
    const title = await waitFor(() => {
      const node = document.querySelector<HTMLElement>(".mp-work-poster-wall .mp-work-poster-title");
      expect(node).toBeTruthy();
      return node!;
    });
    fireEvent.doubleClick(title);
    await waitFor(() => expect(document.querySelector('.mp-work-cover[data-work-thumbnail="cover-1"]')).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: "更多" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "设为封面" }));
    // Optimistic: the chosen still is the cover before the backend answers.
    expect(document.querySelector('.mp-work-cover[data-work-thumbnail="still-1"]')).toBeTruthy();

    await act(async () => {
      rejectCover(new Error("invalid_input"));
      await pendingCover.catch(() => undefined);
    });
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("封面保存失败，已恢复原封面"));
    expect(document.querySelector('.mp-work-cover[data-work-thumbnail="cover-1"]')).toBeTruthy();
  });

  it("h0_l33_scrape_actions_live_in_the_work_menu", async () => {
    const folder = driveEntry("work-1", "ABP-123 作品");
    const detail: WorkDetail = {
      folderId: "work-1", coverage: "complete", cover: null, totalSizeBytes: 0,
      videos: [{ entry: driveEntry("video-1", "ABP-123.mp4", "video"), subtitleEntryIds: [], history: null }],
      stills: [], subfolders: [], others: [], alsoIn: [],
    };
    const job = {
      open: false, rows: [], ops: [], works: [], busy: false, error: "", cursor: null, overwrite: false,
      setOverwrite: vi.fn(), check: vi.fn(), eligible: () => false, selected: [],
      startPreview: vi.fn(async () => {}), chooseCandidate: vi.fn(async () => {}), cancelPreview: vi.fn(),
      commitSelected: vi.fn(async () => {}), retryOp: vi.fn(async () => {}), discardOp: vi.fn(async () => {}),
      retryAllOps: vi.fn(async () => {}), discardAllOps: vi.fn(async () => {}), refreshOps: vi.fn(async () => {}),
      progressRows: [], progressVisible: false, progressLabel: "", progressFailed: false, progressError: "",
    } as unknown as ScrapeJob;
    render(<LibraryWorkRoute
      work={work("work-1")}
      job={job}
      saveCode={async () => {}}
      metadataSection={null}
      trail={[
        { id: "root", label: "影库", current: false, target: { kind: "root" } },
        { id: "work-work-1", label: "作品 work-1", current: true, target: null },
      ]}
      onTrail={() => {}}
      folder={folder}
      detail={detail}
      thumbnails={new Map()}
      onVisibleThumbnails={() => {}}
      onPlay={() => {}}
      onSetCover={() => {}}
    />);
    fireEvent.click(screen.getByRole("button", { name: "更多" }));
    expect(await screen.findByRole("menuitem", { name: "重新刮削" })).toBeTruthy();
    fireEvent.click(screen.getByRole("menuitem", { name: "手动填番号" }));
    expect(await screen.findByRole("textbox", { name: "手动填番号" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "重新刮削" })).toBeNull();

    render(<MetadataSection
      detail={{ ...libraryDetailForMetadata(), releaseDate: "2023-04-15" }}
      subtitleCount={0}
      subtitleNames={[]}
      thumbnailUrls={new Map()}
      tagOptions={[]}
      port={{ tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })) }}
      sessionId={SESSION}
      onOpenEntity={vi.fn()}
      onOpenTag={vi.fn()}
    />);
    expect(screen.getByText("发行日期")).toBeTruthy();
    expect(screen.queryByText("发行", { exact: true })).toBeNull();
  });

  it("h0_l34_tag_rows_capped_and_fan_art_without_the_white_line", () => {
    const css = fs.readFileSync(path.resolve(import.meta.dirname, "../../src/features/library/library-entities.css"), "utf8");
    expect(ruleBody(css, ".mp-lib-tag-row")).toContain("max-width: 220px");
    const slot = ruleBody(css, ".mp-lib-fan-slot");
    expect(slot).not.toContain("surface-elevated-shadow");
    expect(slot).toContain("surface-panel-shadow");
  });

  it("h0_l35_entity_names_share_one_scale_and_one_separator", () => {
    const css = fs.readFileSync(path.resolve(import.meta.dirname, "../../src/features/library/library-entities.css"), "utf8");
    expect(ruleBody(css, ".mp-lib-actor-name")).toContain("font-size: var(--font-size-title)");
    expect(ruleBody(css, ".mp-lib-entity-card-name")).toContain("font-size: var(--font-size-title)");
    const summary: WorkSummary = {
      folderId: "w1", coverage: "complete", isWork: true, videoCount: 1, imageCount: 0,
      subtitleCount: 1, countsTruncated: false, cover: null, firstVideoId: null, resume: null,
    };
    const meta = buildCardDetails([work("w1", { code: null })], [driveEntry("w1", "文件夹")], { w1: summary }).w1?.displayMeta ?? "";
    expect(meta).not.toContain("，");
    expect(meta).toBe("无番号 · 1 个视频");
  });

  it("h0_w2_card_meta_leaves_subtitles_to_the_badge", () => {
    const summary: WorkSummary = {
      folderId: "w1", coverage: "complete", isWork: true, videoCount: 1, imageCount: 0,
      subtitleCount: 2, countsTruncated: false, cover: null, firstVideoId: null, resume: null,
    };
    const meta = buildCardDetails([work("w1")], [driveEntry("w1", "文件夹")], { w1: summary }).w1?.displayMeta ?? "";
    expect(meta).toBe("1 个视频");
    expect(meta).not.toContain("字幕");
  });
});

function libraryDetailForMetadata(): LibraryWorkDetail {
  return {
    folderId: "w1", code: null, manualCode: null, title: "作品 w1", originalTitle: null,
    releaseDate: null, runtimeMin: null, rating: null, plot: null, source: null, state: "scraped",
    actors: [], directors: [], tags: [], series: null, studio: null, label: null,
  };
}
