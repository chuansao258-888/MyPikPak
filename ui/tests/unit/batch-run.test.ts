import { describe, expect, it } from "vitest";
import type { LibraryWork, ScrapeCandidate } from "../../src/domain/library";
import { BatchRunRegistry, type RunSnapshot } from "../../src/features/library/scrapeJob/batchRun";
import type { PreviewRow } from "../../src/features/library/scrapeJob/rows";

const candidate = (id: string): ScrapeCandidate => ({
  candidateId: id,
  title: `Title ${id}`,
  maker: "Studio",
  releaseDate: "2026-12-30",
  runtimeMin: 120,
  performers: [],
  cover: "dmm_official_hd",
  tags: 0,
  actors: 0,
  directors: 0,
  fields: [],
});

const work = (id: string): LibraryWork => ({
  folderId: id,
  rootId: "r1",
  code: `ABC-${id}`,
  manualCode: null,
  title: `Work ${id}`,
  state: "unscraped",
  visible: true,
  releaseDate: null,
  discoveredAtMs: 0,
  hasSubtitle: false,
  subtitleCount: 0,
});

const row = (id: string, outcome?: PreviewRow["outcome"], extra: Partial<PreviewRow> = {}): PreviewRow => ({
  work: work(id),
  attempt: 1,
  checked: false,
  outcome,
  ...extra,
});

const eligible = (r: PreviewRow) =>
  r.outcome?.kind === "matched" && !r.choosing && !r.step && !r.skipped && r.refused === undefined;

const snap = (rows: PreviewRow[], writes: RunSnapshot["writes"] = new Map(), opByFolder: RunSnapshot["opByFolder"] = new Map()): RunSnapshot => ({
  rowsById: new Map(rows.map((r) => [r.work.folderId, r])),
  writes,
  opByFolder,
  eligible,
});

describe("BatchRunRegistry", () => {
  it("groups auto commits by run options and newest owner", () => {
    const registry = new BatchRunRegistry();
    const run1 = registry.create(["a", "b"], { overwriteCover: false, withSubtitles: true, auto: true })!;
    const run2 = registry.create(["b", "c"], { overwriteCover: true, withSubtitles: false, auto: true })!;
    registry.attachJob(run1.id, "job-1");
    registry.attachJob(run2.id, "job-1");

    const rows = [
      row("a", { kind: "matched", value: candidate("a") }),
      row("b", { kind: "matched", value: candidate("b") }),
      row("c", { kind: "matched", value: candidate("c") }),
      row("d", { kind: "ambiguous", value: [candidate("d1"), candidate("d2")] }),
    ];

    const groups = registry.collectAutoCommits(rows, snap(rows));
    expect(groups).toEqual([
      { runId: run1.id, jobId: "job-1", folderIds: ["a"], overwriteCover: false, withSubtitles: true, suppressWriteNotice: true },
      { runId: run2.id, jobId: "job-1", folderIds: ["b", "c"], overwriteCover: true, withSubtitles: false, suppressWriteNotice: true },
    ]);
  });

  it("never auto-commits refused, ambiguous, non-auto, or skipped rows", () => {
    const registry = new BatchRunRegistry();
    const autoRun = registry.create(["m1", "refused", "amb", "skip"], { overwriteCover: false, withSubtitles: true, auto: true })!;
    const manualRun = registry.create(["man"], { overwriteCover: false, withSubtitles: true, auto: false })!;
    registry.attachJob(autoRun.id, "job-1");
    registry.attachJob(manualRun.id, "job-1");
    registry.markRefused(["refused"]);

    const rows = [
      row("m1", { kind: "matched", value: candidate("m1") }),
      row("refused", { kind: "matched", value: candidate("refused") }),
      row("amb", { kind: "ambiguous", value: [candidate("1"), candidate("2")] }),
      row("skip", { kind: "matched", value: candidate("skip") }, { skipped: true }),
      row("man", { kind: "matched", value: candidate("man") }),
    ];

    const groups = registry.collectAutoCommits(rows, snap(rows));
    expect(groups.map((g) => g.folderIds)).toEqual([["m1"]]);
  });

  it("emits one notice per run with its counts and switches chip to choose when ambiguous exists", () => {
    const registry = new BatchRunRegistry();
    const run = registry.create(["w", "a", "n", "f"], { overwriteCover: false, withSubtitles: true, auto: true })!;
    registry.attachJob(run.id, "job-1");

    const rows = [
      row("a", { kind: "ambiguous", value: [candidate("1"), candidate("2")] }),
      row("n", { kind: "not_found" }),
      row("f", { kind: "failed", value: "network_failed" }),
    ];
    const writes: RunSnapshot["writes"] = new Map([
      ["w", { state: "written", row: row("w", { kind: "matched", value: candidate("w") }) }],
    ]);

    expect(registry.collectNotices(snap(rows, new Map([["w", { state: "writing", row: row("w") }]])))).toEqual([]);
    const notices = registry.collectNotices(snap(rows, writes));
    expect(notices).toEqual([{
      runId: run.id,
      chip: "choose",
      counts: { auto: true, written: 1, ready: 0, toChoose: 1, notFound: 1, failedOrCheck: 1, writeFailed: 0 },
    }]);
    expect(registry.collectNotices(snap(rows, writes))).toEqual([]);
  });

  it("stops notices after clearJob and keeps suppressWriteNotice false after notice fired", () => {
    const registry = new BatchRunRegistry();
    const run = registry.create(["a", "b"], { overwriteCover: true, withSubtitles: false, auto: true })!;
    registry.attachJob(run.id, "job-1");

    const rowsBefore = [
      row("b", { kind: "ambiguous", value: [candidate("b1"), candidate("b2")] }),
    ];
    const writes: RunSnapshot["writes"] = new Map([
      ["a", { state: "written", row: row("a", { kind: "matched", value: candidate("a") }) }],
    ]);
    expect(registry.collectNotices(snap(rowsBefore, writes))).toHaveLength(1);

    const rowsAfterChoice = [row("b", { kind: "matched", value: candidate("b1") })];
    expect(registry.collectAutoCommits(rowsAfterChoice, snap(rowsAfterChoice, writes))).toEqual([
      { runId: run.id, jobId: "job-1", folderIds: ["b"], overwriteCover: true, withSubtitles: false, suppressWriteNotice: false },
    ]);

    registry.clearJob("job-1");
    expect(registry.hasRuns()).toBe(false);
  });

  it("never re-sends a given-back work automatically and counts it as ready", () => {
    const registry = new BatchRunRegistry();
    const run = registry.create(["a", "b"], { overwriteCover: false, withSubtitles: true, auto: true })!;
    registry.attachJob(run.id, "job-1");
    registry.markGivenBack(["a"]);

    const rows = [
      row("a", { kind: "matched", value: candidate("a") }),
      row("b", { kind: "matched", value: candidate("b") }),
    ];
    const groups = registry.collectAutoCommits(rows, snap(rows));
    expect(groups.map((g) => g.folderIds)).toEqual([["b"]]);

    const writes: RunSnapshot["writes"] = new Map([
      ["b", { state: "written", row: row("b", { kind: "matched", value: candidate("b") }) }],
    ]);
    expect(registry.collectNotices(snap([rows[0]!], writes))).toEqual([{
      runId: run.id,
      chip: undefined,
      counts: { auto: true, written: 1, ready: 1, toChoose: 0, notFound: 0, failedOrCheck: 0, writeFailed: 0 },
    }]);
  });
});
