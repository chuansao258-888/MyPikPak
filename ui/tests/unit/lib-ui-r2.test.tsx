// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { WorkPage } from "../../src/components/works/WorkPage";
import type { DriveEntry, WorkDetail } from "../../src/components/works/types";
import type { WorkSummary } from "../../src/domain/collectionWorks";
import { continueShelfWorks, shelfSections } from "../../src/features/library/components/Shelf";
import type { LibraryWork } from "../../src/domain/library";
import { anchorRowScrollTop, planAnchorRestore } from "../../src/components/works/restoreAnchor";
import { FacetBar } from "../../src/features/library/components/FacetBar";

afterEach(cleanup);

const UI_ROOT = path.resolve(import.meta.dirname, "..", "..");
const readUi = (rel: string) => fs.readFileSync(path.join(UI_ROOT, rel), "utf8");

function ruleBody(css: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return [...css.matchAll(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`, "g"))].map((match) => match[1] ?? "").join("\n");
}

function paddingLeft(body: string): number {
  const match = /(?:^|[;{])\s*padding:\s*([^;]+);/.exec(body);
  if (!match) return Number.NaN;
  const parts = match[1]!.trim().split(/\s+/);
  return Number.parseFloat(parts[1] ?? parts[0]!);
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
    resume: { entryId: "video-1", positionMs: 30, durationMs: 100, ...(updatedAtMs === undefined ? {} : { updatedAtMs }) },
  };
}

const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true, code: `ABP-${id}`, manualCode: null,
  title: `Title ${id}`, releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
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
    expect(document.querySelector(".mp-cover-backdrop")).toBeNull();
  });

  it("lur2_1_portrait_capped_and_centred", () => {
    const cover = renderWorkPage();
    loadImage(".mp-work-cover .mp-cover-foreground", 420, 600);
    expect(cover.style.getPropertyValue("--cover-ratio")).toBe("0.7");
    expect(cover.style.getPropertyValue("--cover-max")).toBe("336.00px");
    const css = readUi("src/components/styles/features/collections-works.css");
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
    expect(document.querySelectorAll(".mp-cover-backdrop").length).toBe(0);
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

describe("LUR2-13/14/15 toolbar surfaces", () => {
  it("lur2_13_sort_heading_aligned_and_bold", () => {
    const css = readUi("src/components/styles/components/menu.css");
    const heading = ruleBody(css, ".mp-sort-heading, .mp-upload-menu-heading");
    const padding = ruleBody(css, ".mp-sort-heading");
    const item = ruleBody(css, ".mp-drive-menu button");
    expect(heading).toContain("font-weight: 600");
    expect(heading).not.toContain("font-weight: 500");
    const headingLeft = paddingLeft(padding);
    expect(headingLeft).toBe(10);
    expect(Math.abs(headingLeft - paddingLeft(item))).toBeLessThanOrEqual(1);
  });

  it("lur2_14_library_pickers_match_toolbar_button", () => {
    const css = readUi("src/features/library/library-entities.css");
    const rule = ruleBody(css, ".mp-library-entity-pickers button");
    expect(rule).toContain("height: 30px");
    expect(rule).toContain("border: 0");
    expect(rule).toContain("border-radius: var(--radius-pill)");
    expect(rule).toContain("background: var(--surface-toolbar-bg)");
    expect(rule).toContain("box-shadow: 0 0 0 1px var(--surface-toolbar-action-border)");
    expect(rule).toContain("font-size: 13px");
    const on = ruleBody(css, ".mp-library-entity-pickers button.is-on");
    expect(on).toContain("color: var(--color-accent-text)");
    expect(on).toContain("background: var(--color-accent-tint)");
  });

  it("lur2_15_library_chips_same_height_as_files", () => {
    const libraryCss = readUi("src/features/library/library.css");
    const chipsCss = readUi("src/components/styles/components/chips.css");
    const libraryChip = ruleBody(libraryCss, ".mp-library-state-chips .mp-filter-chip.mp-filter-chip");
    const filesChips = ruleBody(chipsCss, ".mp-filter-chips");
    expect(libraryChip).toContain("height: 30px");
    expect(libraryChip).toContain("font-size: 13px");
    expect(libraryChip).toContain("width: auto");
    expect(filesChips).toContain("height: 30px");
    const view = render(<FacetBar filter={{ actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null }} facets={{}} onChange={vi.fn()} sort="added" onSort={vi.fn()} total={40} unscraped={12} failed={0} subtitled={0} />);
    const group = view.container.querySelector(".mp-filter-chips.mp-library-state-chips")!;
    expect(group).toBeTruthy();
    expect(group.classList.contains("mp-filter-chips--sm")).toBe(false);
  });
});

describe("R4 restore anchor", () => {
  const entries = (count: number, start = 0) => Array.from({ length: count }, (_, index) => ({ id: `w${start + index}` }));

  it("lur2_r4_deep_restore_row_500", () => {
    const rows = entries(600);
    const plan = planAnchorRestore({
      anchor: { folderId: "w500", entityId: null, offsetPx: 100 },
      entries: rows, pagesAttempted: 2, canLoadMore: true,
      columns: 4, rowHeight: 240, rowGap: 24, listOffset: 0,
    });
    expect(plan).toEqual({ action: "scroll", scrollTop: 32900 });
    // 125 full rows × 264 px stride − the card's 100 px viewport offset.
    expect(anchorRowScrollTop(500, 4, 240, 24, 100)).toBe(32900);
  });

  it("lur2_r4_restore_after_filter_reload", () => {
    const anchor = { folderId: "w500", entityId: null, offsetPx: 0 };
    const base = { anchor, columns: 3, rowHeight: 240, rowGap: 24, canLoadMore: true };
    // The first page is not painted yet: wait for it.
    expect(planAnchorRestore({ ...base, entries: [], pagesAttempted: 0 })).toEqual({ action: "wait" });
    // The anchor is not in the first page: pull pages, at most ten.
    expect(planAnchorRestore({ ...base, entries: entries(96), pagesAttempted: 0 }))
      .toEqual({ action: "load", pages: 1 });
    expect(planAnchorRestore({ ...base, entries: entries(96), pagesAttempted: 9 }))
      .toEqual({ action: "load", pages: 10 });
    // Ten pages later the work really is gone: top of the list + in-page note.
    expect(planAnchorRestore({ ...base, entries: entries(96), pagesAttempted: 10 }))
      .toEqual({ action: "missing", scrollTop: 0 });
    // After the filtered reload the anchor is there: row 4 at the 264 px stride.
    expect(planAnchorRestore({ ...base, anchor: { folderId: "w12", entityId: null, offsetPx: 0 }, entries: entries(200), pagesAttempted: 0 }))
      .toEqual({ action: "scroll", scrollTop: 1056 });
  });
});
