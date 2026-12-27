import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { EMPTY_LIBRARY_FILTER, sameFilter } from "../../src/features/library/hooks/useWorkRoute/stack";
import { hasActiveLibraryFilter } from "../../src/features/library/domain/facetQuery";
import { additions } from "../../src/features/library/components/scrapeResult";
import { zhCN } from "../../src/locales/zh-CN";

describe("lc86_lc91 library rules", () => {
  it("lc86_query_is_part_of_the_place", () => {
    const filter = { ...EMPTY_LIBRARY_FILTER, query: "ABC123" };
    expect(sameFilter(filter, EMPTY_LIBRARY_FILTER)).toBe(false);
    expect(hasActiveLibraryFilter(filter)).toBe(true);
  });
  it("lc88_removals_are_shown_even_without_additions", () => {
    expect(additions({ candidateId: "1", title: "", maker: "", releaseDate: "", runtimeMin: null, performers: [], cover: "dmm_official_hd", tags: 0, actors: 0, directors: 0, fields: [], removedActors: ["示例演员甲"] }, false)).toContain("移除演员：示例演员甲");
  });
  it("lc89_refusal_names_the_time", () => {
    expect(zhCN.library.scrape.refused("JavDB", "14:35")).toBe("JavDB 限制了访问，约 14:35 后再重试");
    expect(zhCN.library.scrape.refused("JavDB")).toBe("JavDB 限制了访问，请稍后再试");
  });
  it("lc90_entity_uses_the_place_count_when_known", () => {
    const page = readFileSync(resolve(import.meta.dirname, "../../src/features/library/LibraryPage.tsx"), "utf8");
    expect(page).toContain("count={model.placeTotal ?? entityCount}");
  });
  it("lc91_path_replaces_the_count_line", () => {
    const page = readFileSync(resolve(import.meta.dirname, "../../src/features/library/LibraryPage.tsx"), "utf8");
    const css = readFileSync(resolve(import.meta.dirname, "../../src/features/library/library.css"), "utf8");
    expect(page).toContain("meta={selectedWork || entity ? null : headerMeta}");
    expect(css).toContain(".mp-library-sticky-inner > .mp-work-route-bar { margin-top: var(--space-16); }");
  });
  it("lc87_start_notice_explains_background", () => {
    expect(zhCN.library.actorPhotos.started).toBe("正在获取头像，可以切换到其他页面");
  });
});
