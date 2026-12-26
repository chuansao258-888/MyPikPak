// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { WorkPage } from "../../src/components/works/WorkPage";
import { zhCN } from "../../src/locales/zh-CN";
import type { DriveEntry, WorkDetail } from "../../src/components/works/types";
import type { WorkSummary } from "../../src/domain/collectionWorks";
import { continueShelfWorks, shelfSections } from "../../src/features/library/components/Shelf";
import type { LibraryWork } from "../../src/domain/library";
import { anchorRowScrollTop, planAnchorRestore } from "../../src/components/works/restoreAnchor";
import { applyPosterSelection } from "../../src/features/library/domain/facetQuery";

afterEach(cleanup);

const UI_ROOT = path.resolve(import.meta.dirname, "..", "..");
const readUi = (rel: string) => fs.readFileSync(path.join(UI_ROOT, rel), "utf8");

function ruleBody(css: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return [...css.matchAll(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`, "g"))].map((match) => match[1] ?? "").join("\n");
}

const folder: DriveEntry = { id: "w1", name: "示例作品", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
const video: DriveEntry = { id: "video-1", name: "示例作品.mp4", kind: "file", category: "video", sizeBytes: 1024, modifiedAt: null, starred: false };
const coverEntry: DriveEntry = { id: "cover-1", name: "cover.jpg", kind: "file", category: "image", sizeBytes: 2048, modifiedAt: null, starred: false };

function workDetail(): WorkDetail {
  return {
    folderId: "w1", coverage: "complete",
    cover: { entryId: coverEntry.id, modifiedAt: null, source: "manual" },
    totalSizeBytes: 1024,
    videos: [{ entry: video, subtitleEntryIds: [], history: null }],
    stills: [], subfolders: [], others: [], alsoIn: [],
  };
}

function renderWorkPage(coverUrl?: string) {
  render(<WorkPage
    labels={zhCN.shell.works.workPage}
    folder={folder}
    detail={workDetail()}
    thumbnails={new Map([[coverEntry.id, "/thumb.png"]])}
    coverUrl={coverUrl}
    onPlay={() => {}} onReveal={() => {}} onDownload={() => {}} onAdd={() => {}}
    onOpenStill={() => {}} onSetCover={() => {}} onRemove={() => {}} onAlsoIn={() => {}}
  />);
  return document.querySelector<HTMLElement>(".mp-work-cover")!;
}

function loadImage(selector: string, width: number, height: number) {
  const image = document.querySelector<HTMLImageElement>(selector);
  if (!image) throw new Error(`missing image ${selector}`);
  Object.defineProperty(image, "naturalWidth", { configurable: true, value: width });
  Object.defineProperty(image, "naturalHeight", { configurable: true, value: height });
  fireEvent.load(image);
}

function resumeSummary(folderId: string, updatedAtMs?: number): WorkSummary {
  return {
    folderId, coverage: "complete", isWork: true, videoCount: 1, imageCount: 0,
    subtitleCount: 0, countsTruncated: false, cover: null, firstVideoId: "video-1",
    resume: { entryId: "video-1", positionMs: 30, durationMs: 100, updatedAtMs: updatedAtMs ?? 0 },
  };
}

const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true, code: `ABP-${id}`, manualCode: null,
  title: `Title ${id}`, releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
});

describe("UI-83 g notice of a work", () => {
  it("ui83_the_notice_stands_under_the_title_with_and_without_details", () => {
    const props = {
      labels: zhCN.shell.works.workPage, folder, thumbnails: new Map<string, string>(),
      notice: <p data-testid="notice">x</p>, metadataSection: <p data-testid="meta">y</p>,
      onPlay: () => {}, onReveal: () => {}, onDownload: () => {}, onAdd: () => {},
      onOpenStill: () => {}, onSetCover: () => {}, onRemove: () => {}, onAlsoIn: () => {},
    };
    const { rerender } = render(<WorkPage {...props} detail={null} />);
    expect(screen.getByTestId("notice")).toBeTruthy();
    expect(screen.queryByTestId("meta")).toBeNull();
    rerender(<WorkPage {...props} detail={workDetail()} />);
    expect(screen.getByTestId("notice").nextElementSibling).toBe(screen.getByTestId("meta"));
  });
});

describe("LUR2-1/R5/R9 hero cover", () => {
  it("lur2_1_cover_box_follows_natural_ratio", () => {
    const cover = renderWorkPage();
    // LUR2-1: before any layer decodes the box holds the 1.5 placeholder.
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe("1.5");
    loadImage(".mp-work-cover .mp-cover-foreground", 800, 538);
    const ratio = 800 / 538;
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe(String(ratio));
    expect(cover.style.getPropertyValue("--cover-max")).toBe(`${(480 * ratio).toFixed(2)}px`);
    // LUR2-1: no blurred matte behind the hero picture.
    expect(document.querySelector(".mp-cover-matte")).toBeNull();
  });

  it("lur2_1_portrait_capped_and_centred", () => {
    const cover = renderWorkPage();
    loadImage(".mp-work-cover .mp-cover-foreground", 420, 600);
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe("0.7");
    expect(cover.style.getPropertyValue("--cover-max")).toBe("336.00px");
    const css = readUi("src/components/styles/components/work-page.css");
    const ownRule = ruleBody(css, ".mp-work-cover");
    expect(ownRule).toContain("max-height: 480px");
    expect(ownRule).toContain("margin-inline: auto");
    const layout = ruleBody(css, ".mp-work-page .mp-work-cover");
    expect(layout).toContain("var(--cover-max");
    expect(layout).toContain("justify-self: center");
  });

  it("lur2_r5_hero_ratio_from_sharp_layer", () => {
    const cover = renderWorkPage("/sharp.png");
    const layers = document.querySelectorAll<HTMLImageElement>(".mp-cover-foreground");
    expect(layers.length).toBe(2);
    loadImage(".mp-work-cover .mp-cover-foreground", 320, 200);
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe(String(320 / 200));
    // R5: the sharp layer arrives later and wins the frame ratio.
    loadImage(".mp-work-cover-sharp .mp-cover-foreground", 800, 538);
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe(String(800 / 538));
    expect(document.querySelectorAll(".mp-cover-matte").length).toBe(0);
  });

  it("lur2_r9_collection_work_page_hero", () => {
    // R9: 片单 renders the same WorkPage with a sharp coverUrl; the hero ratio
    // comes from that layer, so both work pages stay identical.
    const cover = renderWorkPage("/collection-sharp.png");
    loadImage(".mp-work-cover .mp-cover-foreground", 960, 540);
    loadImage(".mp-work-cover-sharp .mp-cover-foreground", 420, 600);
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe("0.7");
    expect(cover.style.getPropertyValue("--cover-max")).toBe("336.00px");
  });

  it("lur2_r5_thumb_never_overrides_sharp", () => {
    // LUB-CR-15: priority is sharp > thumbnail; a late thumbnail decode must
    // not pull the frame back to the coarse ratio.
    const cover = renderWorkPage("/sharp.png");
    loadImage(".mp-work-cover-sharp .mp-cover-foreground", 800, 538);
    loadImage(".mp-work-cover .mp-cover-foreground", 320, 200);
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe(String(800 / 538));
  });
});

describe("LUR2-12/LUR2-17 shelves", () => {
  it("lur2_12_no_recent_shelf", () => {
    const summaries = { w1: resumeSummary("w1", 10), w2: resumeSummary("w2", 20) };
    const sections = shelfSections([work("w1"), work("w2")], summaries);
    expect(sections.map((section) => section.key)).toEqual(["continue"]);
    expect(sections.map((section) => section.title)).not.toContain("最近加入");
  });

  it("lur2_12_continue_shelf_shown_when_resume_exists", () => {
    expect(shelfSections([work("w1"), work("w2")], {})).toEqual([]);
    const idle: WorkSummary = { ...resumeSummary("w1"), resume: null };
    expect(shelfSections([work("w1")], { w1: idle })).toEqual([]);
    const sections = shelfSections([work("w1"), work("w2")], { w1: idle, w2: resumeSummary("w2") });
    expect(sections).toHaveLength(1);
    expect(sections[0]!.key).toBe("continue");
    expect(sections[0]!.title).toBe("继续观看");
    expect(sections[0]!.works.map((item) => item.folderId)).toEqual(["w2"]);
  });

  it("lur2_17_continue_shelf_sorted_by_last_watched", () => {
    const works = [work("a"), work("b"), work("c"), work("d"), work("e")];
    const summaries = {
      a: resumeSummary("a", 100),
      b: resumeSummary("b", 300),
      c: resumeSummary("c"),
      d: resumeSummary("d", 200),
      e: resumeSummary("e"),
    };
    expect(continueShelfWorks(works, summaries).map((item) => item.folderId)).toEqual(["b", "d", "a", "c", "e"]);
    // Equal timestamps keep the wall's own order.
    expect(continueShelfWorks(works, { c: resumeSummary("c", 5), e: resumeSummary("e", 5) }).map((item) => item.folderId))
      .toEqual(["c", "e"]);
  });
});

describe("R4 restore anchor", () => {
  const entries = (count: number, start = 0) => Array.from({ length: count }, (_, index) => ({ id: `w${start + index}` }));
  const basePlan = {
    loaded: true, loading: false, userScrolled: false,
    columns: 3, rowHeight: 240, rowGap: 24, canLoadMore: true,
  };

  it("lur2_r4_deep_restore_row_500", () => {
    const rows = entries(600);
    const plan = planAnchorRestore({
      ...basePlan,
      anchor: { folderId: "w500", offsetPx: 100 },
      entries: rows, pagesAttempted: 2,
      columns: 4,
    });
    expect(plan).toEqual({ action: "scroll", scrollTop: 32900 });
    // 125 full rows × 264 px stride − the card's 100 px viewport offset.
    expect(anchorRowScrollTop(500, 4, 240, 24, 100)).toBe(32900);
  });

  it("lur2_r4_restore_after_filter_reload", () => {
    const anchor = { folderId: "w500", offsetPx: 0 };
    const base = { ...basePlan, anchor };
    // The first page is not painted yet: wait for it.
    expect(planAnchorRestore({ ...base, entries: [], pagesAttempted: 0, loaded: false, loading: true })).toEqual({ action: "wait" });
    // The anchor is not in the first page: pull pages, at most ten.
    expect(planAnchorRestore({ ...base, entries: entries(96), pagesAttempted: 0 }))
      .toEqual({ action: "load", pages: 1 });
    expect(planAnchorRestore({ ...base, entries: entries(96), pagesAttempted: 9 }))
      .toEqual({ action: "load", pages: 10 });
    // Ten pages later the work really is gone: top of the list + in-page note.
    expect(planAnchorRestore({ ...base, entries: entries(96), pagesAttempted: 10 }))
      .toEqual({ action: "missing", scrollTop: 0 });
    // After the filtered reload the anchor is there: row 4 at the 264 px stride.
    expect(planAnchorRestore({ ...base, anchor: { folderId: "w12", offsetPx: 0 }, entries: entries(200), pagesAttempted: 0 }))
      .toEqual({ action: "scroll", scrollTop: 1056 });
  });

  it("lur2_r4_no_duplicate_load_more", () => {
    const input = { ...basePlan, anchor: { folderId: "w500", offsetPx: 0 }, entries: entries(96) };
    // One page per answered response…
    expect(planAnchorRestore({ ...input, pagesAttempted: 0, loading: false })).toEqual({ action: "load", pages: 1 });
    // …and never a second request while the first is still in flight.
    expect(planAnchorRestore({ ...input, pagesAttempted: 1, loading: true })).toEqual({ action: "wait" });
    expect(planAnchorRestore({ ...input, pagesAttempted: 1, loading: false })).toEqual({ action: "load", pages: 2 });
  });

  it("lur2_r4_user_scroll_cancels_restore", () => {
    const input = { ...basePlan, anchor: { folderId: "w500", offsetPx: 0 }, entries: entries(96), pagesAttempted: 1 };
    expect(planAnchorRestore({ ...input, userScrolled: true })).toEqual({ action: "idle" });
    expect(planAnchorRestore({ ...input, userScrolled: false })).toEqual({ action: "load", pages: 2 });
  });

  it("lur2_r4_empty_loaded_view_reports_missing", () => {
    const input = { ...basePlan, anchor: { folderId: "w500", offsetPx: 0 }, entries: [] as { id: string }[] };
    // Still loading the first page: wait, do not declare the anchor gone.
    expect(planAnchorRestore({ ...input, loaded: false, loading: true, pagesAttempted: 0 })).toEqual({ action: "wait" });
    // Loaded and empty with nothing left to page: the work left the list.
    expect(planAnchorRestore({ ...input, loaded: true, loading: false, canLoadMore: false, pagesAttempted: 0 }))
      .toEqual({ action: "missing", scrollTop: 0 });
  });
});

describe("R18 range selection across containers", () => {
  const wall = ["w1", "w2", "w3"];
  const shelf = ["w3", "w1"];

  it("lur2_r18_shelf_wall_shift_never_clears", () => {
    // Wall anchor w2 (not in the resume-ordered shelf): shift-clicking a shelf
    // card falls back to a plain select instead of slicing from index -1.
    expect(applyPosterSelection(["w2"], "w1", { additive: false, range: true }, shelf, "w2")).toEqual(["w1"]);
    // Both ids in the same container: the wall order drives the range.
    expect(applyPosterSelection(["w1"], "w3", { additive: false, range: true }, wall, "w1")).toEqual(["w1", "w2", "w3"]);
    // A stale anchor that no order holds still never clears the selection.
    expect(applyPosterSelection(["w9"], "w1", { additive: false, range: true }, wall, "w9")).toEqual(["w1"]);
  });
});
