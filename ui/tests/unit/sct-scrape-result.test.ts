import { describe, expect, it } from "vitest";
import type { LibraryWork, ScrapeCandidate } from "../../src/domain/library";
import { additions, scrapeResult } from "../../src/features/library/components/scrapeResult";
import { zhCN } from "../../src/locales/zh-CN";

const work: LibraryWork = {
  folderId: "one", rootId: "root", state: "unscraped", visible: true, code: null, manualCode: null,
  title: null, releaseDate: null, discoveredAtMs: 0, hasSubtitle: false, subtitleCount: 0,
};
const hit: ScrapeCandidate = { candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "one", cover: "no_official_cover", tags: 0, actors: 0, directors: 0, fields: [] };

describe("shared scrape result", () => {
  it("sct_3a_explains_missing_and_unreachable_covers", () => {
    const row = { work, attempt: 1, checked: true, outcome: { kind: "matched" as const, value: hit } };
    expect(scrapeResult(row, true)).toMatchObject({ status: zhCN.library.scrape.noCover, why: zhCN.library.scrape.noCoverWhy, noCover: true });
    expect(scrapeResult({ ...row, outcome: { ...row.outcome, value: { ...hit, cover: "cover_unreachable" } } }, true))
      .toMatchObject({ status: zhCN.library.scrape.coverUnreachable, why: zhCN.library.scrape.coverUnreachableWhy });
    expect(additions(hit, true)).not.toContain(zhCN.library.scrape.fields.cover);
  });

  it("lc80_the_line_says_that_a_cover_is_replaced", () => {
    const line = (value: Partial<ScrapeCandidate>, overwrite: boolean) => additions({ ...hit, cover: "dmm_official_hd", fields: ["title"], ...value }, overwrite);
    expect(line({}, true)).toBe("+标题，替换封面");
    expect(line({}, false)).toBe("+标题");
    expect(line({ fields: ["title", "cover"] }, true)).toBe("+标题，+封面");
    for (const cover of ["jav_db_marked", "no_official_cover", "cover_unreachable"] as const) expect(line({ cover }, true)).toBe("+标题");
    expect(zhCN.library.scrape.overwrite).toBe("覆盖已有封面（旧图移到回收站）");
  });
});
