import { describe, expect, it } from "vitest";
import type { LibraryWriteOp } from "../../src/domain/library";
import type { PreviewRow } from "../../src/features/library/scrapeJob";
import { scrapeRows, type ScrapeChip } from "../../src/features/library/scrapePage/useScrapeRows";

const row = (id: string, outcome?: PreviewRow["outcome"]): PreviewRow => ({
  work: { folderId: id, rootId: "", state: "unscraped", visible: true, code: null, manualCode: null, title: null, releaseDate: null, discoveredAtMs: 0, hasSubtitle: false, subtitleCount: 0 },
  attempt: 1, checked: false, outcome,
});

describe("scrape page rows", () => {
  it("sct_3_counts_equal_the_rows_of_every_chip", () => {
    const rows = [row("a"), row("b", { kind: "not_found" })];
    const base = { rows, writes: new Map(), unfinished: [], eligible: (item: PreviewRow) => item.work.folderId === "a" };
    for (const chip of ["all", "writable", "choose", "unmatched", "written"] as ScrapeChip[]) {
      const result = scrapeRows({ ...base, chip });
      expect(result.items).toHaveLength(result.counts[chip]);
    }
  });
  it("sct_3b_order_and_a_row_does_not_move_while_it_is_looked_up", () => {
    const a = row("a");
    const b = row("b");
    const op = { folderId: "a" } as LibraryWriteOp;
    const result = scrapeRows({ rows: [a, b], writes: new Map(), unfinished: [op], eligible: () => false, chip: "all" });
    expect(result.items.map((item) => item.folderId)).toEqual(["a", "b"]);
    expect(result.items[0]?.kind).toBe("unfinished");
    const updated = scrapeRows({ rows: [{ ...a, stage: "metadata" }, { ...b, stage: "cover" }], writes: new Map(), unfinished: [], eligible: () => false, chip: "all" });
    expect(updated.items.map((item) => item.folderId)).toEqual(["a", "b"]);
  });
});
