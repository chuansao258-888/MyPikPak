// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { LibraryPort, LibraryWork, LibraryWriteOp, ScrapeEvent, WriteProgress } from "../../src/domain/library";
import { useScrapeJob } from "./support/scrapeJob";

const ROWS = 2_879;
const WRITES = 2_574;
const LIMIT = 12 * (ROWS + WRITES);

let reads = 0;
function counted<T extends object>(value: T, folderId: string): T & { folderId: string } {
  return Object.defineProperty(value, "folderId", { enumerable: true, get: () => { reads += 1; return folderId; } }) as T & { folderId: string };
}

const work = (index: number): LibraryWork => counted({
  rootId: "root", state: "unscraped" as const, visible: true, code: `ABP-${index}`, manualCode: null, title: `作品 ${index}`,
  releaseDate: null, discoveredAtMs: index, hasSubtitle: false, subtitleCount: 0,
}, `w${index}`);

it("sct_perf_event_one_event_reads_each_row_and_write_a_fixed_number_of_times", async () => {
  const works = Array.from({ length: ROWS }, (_, index) => work(index));
  const ops: LibraryWriteOp[] = Array.from({ length: WRITES }, (_, index) =>
    counted({ opId: `op-${index}`, step: "upload" as const, error: "network_failed" }, `w${index}`));
  const emit: { look?: (event: ScrapeEvent) => void; write?: (event: WriteProgress) => void } = {};
  const port = {
    onScrapeProgress: async (handler: (event: ScrapeEvent) => void) => { emit.look = handler; return () => undefined; },
    onWriteProgress: async (handler: (event: WriteProgress) => void) => { emit.write = handler; return () => undefined; },
    writeOpsList: vi.fn(async () => ops),
    scrapePreview: vi.fn(async () => ({ jobId: "job" })),
  } as unknown as LibraryPort;
  const { result } = renderHook(() => useScrapeJob(port, "s", async () => undefined, works));
  await act(async () => { await result.current.startPreview(works); });
  expect(result.current.rows).toHaveLength(ROWS);
  expect(result.current.unfinished).toHaveLength(WRITES);

  reads = 0;
  act(() => emit.look!({ sessionId: "s", jobId: "job", folderId: "w2800", attempt: 1, outcome: { kind: "not_found" } }));
  const look = reads;
  reads = 0;
  act(() => emit.write!({ sessionId: "s", jobId: "job", opId: "op-2573", folderId: "w2573", step: "replace", error: null }));
  const write = reads;
  expect(result.current.rows[2_800]!.outcome?.kind).toBe("not_found");
  expect(Math.max(look, write), `reads of folderId: look-up ${look}, write ${write}`).toBeLessThanOrEqual(LIMIT);
});

it("sct_perf_event_the_ledger_of_the_writes_keeps_the_same_limit", async () => {
  const works = Array.from({ length: ROWS }, (_, index) => work(index));
  const emit: { look?: (event: ScrapeEvent) => void; write?: (event: WriteProgress) => void } = {};
  const port = {
    onScrapeProgress: async (handler: (event: ScrapeEvent) => void) => { emit.look = handler; return () => undefined; },
    onWriteProgress: async (handler: (event: WriteProgress) => void) => { emit.write = handler; return () => undefined; },
    writeOpsList: vi.fn(async () => []),
    scrapePreview: vi.fn(async () => ({ jobId: "job" })),
    scrapeCommit: vi.fn(() => new Promise(() => undefined)),
  } as unknown as LibraryPort;
  const { result } = renderHook(() => useScrapeJob(port, "s", async () => undefined, works));
  await act(async () => { await result.current.startPreview(works); });
  const hit = { candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "示例", cover: "dmm_official_hd" as const, tags: 0, actors: 0, directors: 0, fields: [] };
  act(() => {
    for (let index = 0; index < WRITES; index += 1) {
      emit.look!({ sessionId: "s", jobId: "job", folderId: `w${index}`, attempt: 1, outcome: { kind: "matched", value: hit } });
    }
  });
  act(() => { void result.current.commitWorks(works.slice(0, WRITES).map((_, index) => `w${index}`)); });
  expect(result.current.writes.size).toBe(WRITES);
  for (const step of ["upload", "done"] as const) {
    reads = 0;
    act(() => emit.write!({ sessionId: "s", jobId: "job", opId: "op-3", folderId: "w3", step, error: null }));
    expect(reads, `reads of folderId at ${step}`).toBeLessThanOrEqual(LIMIT);
  }
  expect(result.current.writes.get("w3")?.state).toBe("written");
});
