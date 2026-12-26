import { describe, expect, it } from "vitest";
import type { LibraryWork, ScrapeCandidate } from "../../src/domain/library";
import { additions, scrapeResult } from "../../src/features/library/components/scrapeResult";
import { zhCN } from "../../src/locales/zh-CN";

const work: LibraryWork = {
  folderId: "one", rootId: "root", state: "unscraped", visible: true, code: null, manualCode: null,
  title: null, releaseDate: null, discoveredAtMs: 0, hasSubtitle: false, subtitleCount: 0,
};
const hit: ScrapeCandidate = { candidateId: "one", title: "one", cover: "no_official_cover", tags: 0, actors: 0, directors: 0, fields: [] };

describe("shared scrape result", () => {
  it("sct_3a_explains_missing_and_unreachable_covers", () => {
    const row = { work, attempt: 1, checked: true, outcome: { kind: "matched" as const, value: hit } };
    expect(scrapeResult(row, true)).toMatchObject({ status: zhCN.library.scrape.noCover, why: zhCN.library.scrape.noCoverWhy, noCover: true });
    expect(scrapeResult({ ...row, outcome: { ...row.outcome, value: { ...hit, cover: "cover_unreachable" } } }, true))
      .toMatchObject({ status: zhCN.library.scrape.coverUnreachable, why: zhCN.library.scrape.coverUnreachableWhy });
    expect(additions(hit, true)).not.toContain(zhCN.library.scrape.fields.cover);
  });
});
