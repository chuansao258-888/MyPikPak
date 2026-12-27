// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { InlineNotice } from "../../src/components";
import type {
  LibraryPort, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeEvent, ScrapeProgress, ScrapeResultsPage, ScrapeStatus, WriteProgress,
} from "../../src/domain/library";
import { applyScrapeEvent, type PreviewRow, type ScrapeJob } from "../../src/features/library/scrapeJob";
import { ScrapeList, useScrapeJob } from "./support/scrapeJob";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";

afterEach(cleanup);

const JOB = "job-1";
const CANDIDATE: ScrapeCandidate = {
  candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "示例作品", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: ["cover"],
};
const DETAIL = { title: "正式标题", code: "ABC-123", performers: ["演员甲", "演员乙"], releaseDate: "2020-01-02" };

function work(index: number): LibraryWork {
  return {
    folderId: `lib-work-${index}`, rootId: "root", state: "unscraped", visible: true,
    code: `ABP-${100 + index}`, manualCode: null, title: `影库示例作品 ${index}`,
    releaseDate: null, discoveredAtMs: index, hasSubtitle: false, subtitleCount: 0,
  };
}

function flush() {
  return act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
}

interface FakePortOptions {
  worksPages?: Array<{ works: LibraryWork[]; nextCursor: string | null; total: number | null }>;
  resultPages?: ScrapeResultsPage[];
  cancel?: () => Promise<void>;
  ops?: LibraryWriteOp[];
  preview?: (input: { folderIds: string[]; placement?: string; requestId: string }, callIndex: number) => Promise<{ jobId: string }>;
}

function makePort(options: FakePortOptions = {}) {
  const emitters: { progress?: (event: ScrapeEvent) => void; writes?: (event: WriteProgress) => void } = {};
  const previewCalls: string[][] = [];
  const previewInputs: Array<{ folderIds: string[]; placement?: string; requestId: string }> = [];
  const worksPageCalls: Array<{ filter: { state: string | null }; cursor?: string | null }> = [];
  const resultCalls: Array<{ cursor: string | null; limit: number; jobId: string }> = [];
  let worksPages = options.worksPages ?? [{ works: [], nextCursor: null, total: 0 }];
  let resultPages = options.resultPages ?? [];
  let status: ScrapeStatus | null = null;
  let cancelImpl = options.cancel ?? (async () => undefined);
  let previewIndex = 0;
  const port = {
    onScrapeProgress: async (handler: (event: ScrapeEvent) => void) => {
      emitters.progress = handler;
      return () => { delete emitters.progress; };
    },
    onWriteProgress: async (handler: (event: WriteProgress) => void) => {
      emitters.writes = handler;
      return () => { delete emitters.writes; };
    },
    writeOpsList: vi.fn(async () => options.ops ?? []),
    scrapePreview: vi.fn(async (input: { folderIds: string[]; placement?: string; requestId?: string }) => {
      previewCalls.push([...input.folderIds]);
      const recorded = { folderIds: [...input.folderIds], placement: input.placement, requestId: input.requestId ?? "" };
      previewInputs.push(recorded);
      const callIndex = previewIndex++;
      if (options.preview) return options.preview(recorded, callIndex);
      return { jobId: JOB };
    }),
    scrapeStatus: vi.fn(async () => {
      if (!status) throw { code: "operation_not_found" };
      return status;
    }),
    scrapeResults: vi.fn(async ({ cursor, limit, jobId }: { cursor?: string | null; limit: number; jobId: string }) => {
      resultCalls.push({ cursor: cursor ?? null, limit, jobId });
      const page = resultPages.shift();
      return page ?? { rows: [] as ScrapeProgress[], nextCursor: null };
    }),
    scrapeRetry: vi.fn(async () => undefined),
    scrapeChoose: vi.fn(async () => undefined),
    scrapeCancel: vi.fn(async () => cancelImpl()),
    scrapeCommit: vi.fn(async ({ folderIds }: { folderIds: string[] }) => ({ opIds: folderIds.map((id) => `op-${id}`) })),
    writeRetry: vi.fn(async () => undefined),
    writeDiscard: vi.fn(async () => undefined),
    worksPage: vi.fn(async (input: { filter: { state: string | null }; cursor?: string | null }) => {
      worksPageCalls.push({ filter: input.filter, cursor: input.cursor });
      const page = worksPages.shift();
      return page ?? { works: [] as LibraryWork[], nextCursor: null, total: null };
    }),
  } as unknown as LibraryPort;
  return {
    port,
    previewCalls,
    previewInputs,
    worksPageCalls,
    resultCalls,
    emit: (event: ScrapeEvent) => emitters.progress?.(event),
    emitWrite: (event: WriteProgress) => emitters.writes?.(event),
    setStatus: (next: ScrapeStatus) => { status = next; },
    setResultPages: (pages: ScrapeResultsPage[]) => { resultPages = pages; },
    setCancel: (next: () => Promise<void>) => { cancelImpl = next; },
  };
}

/** The job as the page 刮削 and the ball get it. */
let now: ScrapeJob;

function Harness({ port, works, extra }: { port: LibraryPort; works: LibraryWork[]; extra?: LibraryWork }) {
  const job = useScrapeJob(port, "session", () => Promise.resolve(), works);
  now = job;
  return <>
    <button type="button" onClick={() => void job.startPreview(works)}>start</button>
    <button type="button" onClick={() => void job.startPreview()}>start-all</button>
    <button type="button" onClick={() => { const last = works[works.length - 1]; if (last) void job.startPreview([last]); }}>start-last</button>
    {extra && <button type="button" onClick={() => void job.startPreview([extra])}>start-extra</button>}
    {job.single ? <ScrapePanel job={job} folderId={job.single} /> : <ScrapeList job={job} />}
    {!job.open && job.error && <InlineNotice tone="error" message={job.error} />}
  </>;
}

async function startSelected(h: ReturnType<typeof makePort>, works: LibraryWork[]) {
  render(<Harness port={h.port} works={works} />);
  fireEvent.click(screen.getByText("start"));
  await waitFor(() => expect(h.port.scrapePreview).toHaveBeenCalled());
  await flush();
}

const list = () => screen.getByRole("region", { name: "刮削" });
const listed = () => list().querySelectorAll(".mp-scrape-row");

function progress(folderId: string, attempt: number, outcome: ScrapeProgress["outcome"]): ScrapeProgress {
  return { sessionId: "session", jobId: JOB, folderId, attempt, outcome };
}

describe("LIB-B29 early row detail", () => {
  it("lib_b29_early_detail_shows_and_writes_only_after_the_outcome", async () => {
    const works = [work(1)];
    const h = makePort();
    await startSelected(h, works);
    const row = await screen.findByText("等待中");

    act(() => {
      h.emit({ sessionId: "session", jobId: JOB, folderId: "lib-work-1", attempt: 1, stage: "cover", detail: DETAIL });
    });
    expect(await screen.findByText("ABC-123 · 正式标题")).toBeVisible();
    expect(screen.getByText("演员甲、演员乙 · 2020-01-02")).toBeVisible();
    expect(screen.getByText("查找中")).toBeVisible();
    expect(screen.getByText("正在匹配封面")).toBeVisible();
    expect(screen.getByRole("status", { name: "正在匹配封面" })).toBeVisible();
    const checkbox = screen.getByRole("checkbox", { name: "ABC-123 · 正式标题" }) as HTMLInputElement;
    expect(checkbox).toBeDisabled();
    const write = screen.getByRole("button", { name: "写入云盘" }) as HTMLButtonElement;
    expect(write).toBeDisabled();
    expect(row).toBeVisible();

    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
    });
    await waitFor(() => expect(checkbox).not.toBeDisabled());
    expect(checkbox).toBeChecked();
    expect(write).not.toBeDisabled();
    expect(h.port.scrapeCommit).not.toHaveBeenCalled();
    fireEvent.click(write);
    await waitFor(() => expect(h.port.scrapeCommit).toHaveBeenCalledWith(expect.objectContaining({
      folderIds: ["lib-work-1"],
    })));
  });
});

describe("LIB-B31 attempts", () => {
  it("lib_b31_older_attempt_and_events_after_the_outcome_are_dropped", () => {
    const base: PreviewRow = { work: work(1), attempt: 1, checked: false };
    const early = applyScrapeEvent(base, {
      sessionId: "session", jobId: JOB, folderId: "lib-work-1", attempt: 1, stage: "cover", detail: DETAIL,
    });
    expect(early.detail?.code).toBe("ABC-123");
    expect(early.stage).toBe("cover");
    const outcome = applyScrapeEvent(early, progress("lib-work-1", 1, { kind: "not_found" }));
    expect(outcome.outcome?.kind).toBe("not_found");

    expect(applyScrapeEvent(outcome, progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }))).toBe(outcome);
    expect(applyScrapeEvent(outcome, {
      sessionId: "session", jobId: JOB, folderId: "lib-work-1", attempt: 1, stage: "cover", detail: DETAIL,
    })).toBe(outcome);
    expect(applyScrapeEvent(early, {
      sessionId: "session", jobId: JOB, folderId: "lib-work-1", attempt: 1, stage: "metadata",
    })).toBe(early);

    const newer = { ...outcome, attempt: 2, outcome: undefined };
    expect(applyScrapeEvent(newer, progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }))).toBe(newer);
    const next = applyScrapeEvent(newer, progress("lib-work-1", 2, { kind: "matched", value: CANDIDATE }));
    expect(next.attempt).toBe(2);
    expect(next.outcome?.kind).toBe("matched");
    expect(next.checked).toBe(true);
  });

  it("lib_b31_retry_and_choose_advance_the_attempt_and_ignore_old_answers", async () => {
    const works = [work(1), work(2)];
    const h = makePort();
    await startSelected(h, works);
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "failed", value: "timeout" }));
      h.emit(progress("lib-work-2", 1, { kind: "ambiguous", value: [CANDIDATE, { ...CANDIDATE, candidateId: "two", title: "候选二" }] }));
    });
    await screen.findByText("超时");

    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(h.port.scrapeRetry).toHaveBeenCalledWith({
      expectedSessionId: "session", jobId: JOB, folderIds: ["lib-work-1"],
    }));
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
    });
    expect(screen.queryByText("匹配")).toBeNull();
    act(() => {
      h.emit(progress("lib-work-1", 2, { kind: "matched", value: CANDIDATE }));
    });
    expect(await screen.findByText("匹配")).toBeVisible();

    const select = screen.getByRole("button", { name: "选择作品" });
    fireEvent.click(select);
    fireEvent.click(await screen.findByRole("radio", { name: /候选二/ }));
    fireEvent.click(screen.getByRole("button", { name: "用这部" }));
    await waitFor(() => expect(h.port.scrapeChoose).toHaveBeenCalledWith({
      expectedSessionId: "session", jobId: JOB, folderId: "lib-work-2", candidateId: "two",
    }));
    act(() => {
      h.emit(progress("lib-work-2", 1, { kind: "not_found" }));
    });
    expect(screen.queryByText("未找到匹配")).toBeNull();
    expect(screen.getAllByText("匹配")).toHaveLength(2);
  });
});

describe("LIB-B33 background job and results", () => {
  it("lib_b33_the_job_runs_without_a_panel_and_view_results_loads_every_page", async () => {
    const works = [work(1), work(2)];
    const h = makePort();
    await startSelected(h, works);
    expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull();
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();

    h.setStatus({ jobId: JOB, total: 2, done: 2, matched: 1, waiting: 0 });
    h.setResultPages([
      { rows: [progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE })], nextCursor: `${JOB}:1` },
      { rows: [progress("lib-work-2", 1, { kind: "not_found" })], nextCursor: null },
    ]);
    expect(now.lookup).toMatchObject({ visible: true, running: true, done: 0, total: 2 });
    expect(now.lookup.matched).toBe(0);
    await act(async () => { await now.openResults(); });

    await waitFor(() => expect(h.resultCalls.map((call) => call.cursor)).toEqual([null, `${JOB}:1`]));
    expect(h.resultCalls.every((call) => call.limit === 500 && call.jobId === JOB)).toBe(true);
    expect(list()).toHaveTextContent("匹配");
    expect(list()).toHaveTextContent("未找到匹配");
    expect(list()).toHaveTextContent("2 / 2");
    expect(now.lookup).toMatchObject({ running: false, done: 2, matched: 1 });
    // SCT-8: the results of a look-up are read once; from then on its events tell the rest.
    await act(async () => { await now.openResults(); });
    expect(h.resultCalls).toHaveLength(2);
  });

  it("lib_b33_scrape_all_takes_every_work_in_one_job_without_another_click", async () => {
    const h = makePort({
      worksPages: [
        { works: [work(1), work(2)], nextCursor: "c1", total: 5 },
        { works: [work(3), work(4)], nextCursor: "c2", total: null },
        { works: [work(5)], nextCursor: null, total: null },
      ],
    });
    render(<Harness port={h.port} works={[]} />);
    fireEvent.click(screen.getByText("start-all"));
    await waitFor(() => expect(h.port.scrapePreview).toHaveBeenCalledTimes(1));
    expect(h.previewCalls[0]).toEqual(["lib-work-1", "lib-work-2", "lib-work-3", "lib-work-4", "lib-work-5"]);
    expect(h.worksPageCalls).toHaveLength(3);
    expect(h.worksPageCalls.every((call) => call.filter.state === "unscraped")).toBe(true);
    expect(h.worksPageCalls.map((call) => call.cursor)).toEqual([null, "c1", "c2"]);
    expect(h.port.scrapeCommit).not.toHaveBeenCalled();
  });

  it("lib_b33_a_partial_write_keeps_the_other_rows", async () => {
    const works = [work(1), work(2), work(3)];
    const h = makePort();
    await startSelected(h, works);
    act(() => {
      for (const item of works) h.emit(progress(item.folderId, 1, { kind: "matched", value: CANDIDATE }));
    });
    await waitFor(() => expect(screen.getAllByText("匹配")).toHaveLength(3));
    const boxes = screen.getAllByRole("checkbox").filter((box) => box.closest(".mp-scrape-row"));
    expect(boxes.length).toBe(3);
    expect(boxes.every((box) => (box as HTMLInputElement).checked)).toBe(true);
    // Matched rows are ticked beforehand; writing still waits for the click.
    fireEvent.click(screen.getByRole("checkbox", { name: /影库示例作品 2/ }));
    expect(h.port.scrapeCommit).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "写入云盘" }));
    await waitFor(() => expect(h.port.scrapeCommit).toHaveBeenCalledWith(expect.objectContaining({
      folderIds: ["lib-work-1", "lib-work-3"],
    })));
    expect(now.rows.map((row) => row.work.folderId)).toEqual(["lib-work-2"]);
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();

    h.setStatus({ jobId: JOB, total: 3, done: 2, matched: 2, waiting: 0 });
    h.setResultPages([{ rows: [progress("lib-work-2", 1, { kind: "matched", value: CANDIDATE })], nextCursor: null }]);
    expect(now.lookup.visible).toBe(true);
    await act(async () => { await now.openResults(); });
    expect(within(list()).getByText(/影库示例作品 2/)).toBeVisible();
    expect(within(list()).queryByText(/影库示例作品 1|影库示例作品 3/)).toBeNull();
    expect(h.port.scrapeCommit).toHaveBeenCalledTimes(1);
  });

  it("lib_b33_background_events_find_their_row_without_scanning", async () => {
    const works = [work(1), work(2), work(3)];
    const h = makePort();
    await startSelected(h, works);
    type FindIndex = (predicate: (value: unknown, index: number, obj: unknown[]) => unknown, thisArg?: unknown) => number;
    const original = Array.prototype.findIndex as FindIndex;
    let rowScans = 0;
    Array.prototype.findIndex = function (this: unknown[], predicate: (value: unknown, index: number, obj: unknown[]) => unknown, thisArg?: unknown) {
      const first = this[0];
      if (first && typeof first === "object" && "work" in first) rowScans += 1;
      return original.call(this, predicate, thisArg);
    } as unknown as typeof Array.prototype.findIndex;
    try {
      act(() => {
        h.emit({ sessionId: "session", jobId: JOB, folderId: "lib-work-2", attempt: 1, stage: "metadata" });
        h.emit({ sessionId: "session", jobId: JOB, folderId: "lib-work-2", attempt: 1, stage: "cover", detail: DETAIL });
        h.emit(progress("lib-work-2", 1, { kind: "matched", value: CANDIDATE }));
        h.emit(progress("lib-work-1", 1, { kind: "not_found" }));
      });
    } finally {
      Array.prototype.findIndex = original as typeof Array.prototype.findIndex;
    }
    expect(rowScans).toBe(0);
    expect(now.lookup).toMatchObject({ visible: true, running: true, done: 2, waiting: 1 });
  });

  it("lib_b33_stop_drops_nothing_when_no_result_is_waiting", async () => {
    const works = [work(1), work(2)];
    const h = makePort();
    await startSelected(h, works);
    expect(now.lookup).toMatchObject({ running: true, dropCount: 0 });
    await act(async () => { await now.stopPreview(); });
    expect(h.port.scrapeCancel).toHaveBeenCalledWith({ expectedSessionId: "session", jobId: JOB });
    expect(now.lookup.visible).toBe(false);
  });

  it("lib_b33_stop_says_how_many_results_would_be_dropped", async () => {
    const works = [work(1), work(2), work(3), work(4)];
    const h = makePort();
    await startSelected(h, works);
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
    });
    expect(await screen.findByText("匹配")).toBeVisible();
    expect(now.lookup).toMatchObject({ running: true, dropCount: 1 });
    // A work to choose counts too, one that was not found has nothing to lose.
    act(() => {
      h.emit(progress("lib-work-2", 1, { kind: "ambiguous", value: [CANDIDATE, { ...CANDIDATE, candidateId: "two" }] }));
      h.emit(progress("lib-work-3", 1, { kind: "not_found" }));
    });
    expect(now.lookup).toMatchObject({ running: true, dropCount: 2 });
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();
    await act(async () => { await now.stopPreview(); });
    expect(h.port.scrapeCancel).toHaveBeenCalledWith({ expectedSessionId: "session", jobId: JOB });
    expect(now.rows).toEqual([]);
  });
});

describe("LIB-B33b join, rollback and LIB-B33c cap", () => {
  it("lib_b33b_a_written_work_that_is_looked_up_again_shows_its_new_result", async () => {
    const works = [work(1), work(2)];
    const h = makePort();
    await startSelected(h, works);
    act(() => { h.emit(progress("lib-work-2", 1, { kind: "matched", value: CANDIDATE })); });
    await screen.findByText("匹配");
    fireEvent.click(screen.getByRole("button", { name: "写入云盘" }));
    await waitFor(() => expect(h.port.scrapeCommit).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByText("start-last"));
    await waitFor(() => expect(h.previewInputs).toHaveLength(2));
    await flush();
    act(() => { h.emit(progress("lib-work-2", 2, { kind: "matched", value: CANDIDATE })); });
    expect(await screen.findByText("匹配")).toBeVisible();
  });

  it("lib_b33b_a_new_job_counts_the_attempts_of_a_kept_row_from_one", async () => {
    const works = [work(1)];
    const h = makePort({ preview: async (_input, index) => ({ jobId: `job-${index + 1}` }) });
    await startSelected(h, works);
    act(() => { h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE })); });
    await screen.findByText("匹配");

    // The first job ended at the service, so the same click begins another one.
    fireEvent.click(screen.getByText("start"));
    await waitFor(() => expect(h.previewInputs).toHaveLength(2));
    await flush();
    expect(screen.queryByText("匹配")).toBeNull();
    act(() => { h.emit({ ...progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }), jobId: "job-2" }); });
    expect(await screen.findByText("匹配")).toBeVisible();
  });

  it("lib_b33b_single_work_during_a_running_job_joins_front_and_keeps_results", async () => {
    const works = [work(1), work(2)];
    const h = makePort();
    render(<Harness port={h.port} works={works} />);
    fireEvent.click(screen.getByText("start"));
    await waitFor(() => expect(h.previewInputs).toHaveLength(1));
    expect(h.previewInputs[0]).toMatchObject({
      placement: "front",
      folderIds: ["lib-work-1", "lib-work-2"],
    });
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-2", 1, { kind: "matched", value: CANDIDATE }));
    });
    await waitFor(() => expect(screen.getAllByText("匹配")).toHaveLength(2));

    fireEvent.click(screen.getByText("start-last"));
    // LIB-B76: its own look-up shows this work only; the other result waits on the page 刮削.
    const panel = screen.getByRole("complementary", { name: "刮削预览" });
    const firstRows = panel.querySelectorAll(".mp-scrape-row");
    expect(firstRows).toHaveLength(1);
    expect(firstRows[0]).toHaveTextContent("影库示例作品 2");
    expect(screen.queryByText("匹配")).toBeNull();
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();
    await waitFor(() => expect(h.previewInputs).toHaveLength(2));
    expect(h.previewInputs[1]).toMatchObject({
      placement: "front",
      folderIds: ["lib-work-2"],
    });
    act(() => {
      h.emit(progress("lib-work-2", 2, { kind: "matched", value: CANDIDATE }));
    });
    await waitFor(() => expect(screen.getAllByText("匹配")).toHaveLength(1));
    expect(panel.querySelector("header [role=status]")).toHaveTextContent("1 / 1");
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();

    // Writing takes this work alone, though the other one is ticked too.
    expect(within(panel).queryByRole("checkbox", { name: "全选" })).toBeNull();
    expect(panel.querySelector("footer")).toHaveTextContent("已选 1 部");
    fireEvent.click(within(panel).getByRole("button", { name: "写入云盘" }));
    await waitFor(() => expect(h.port.scrapeCommit).toHaveBeenCalledWith(expect.objectContaining({ folderIds: ["lib-work-2"] })));
  });

  it("lib_b76_the_results_show_every_work_that_waits", async () => {
    const works = [work(1), work(2)];
    const h = makePort();
    await startSelected(h, works);
    fireEvent.click(screen.getByText("start-last"));
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-2", 2, { kind: "matched", value: CANDIDATE }));
    });
    const panel = screen.getByRole("complementary", { name: "刮削预览" });
    await waitFor(() => expect(panel.querySelector("header [role=status]")).toHaveTextContent("1 / 1"));
    expect(panel.querySelectorAll(".mp-scrape-row")).toHaveLength(1);
    fireEvent.click(within(panel).getByRole("button", { name: "关闭" }));

    h.setStatus({ jobId: JOB, total: 2, done: 2, matched: 2, waiting: 0 });
    h.setResultPages([{ rows: [progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }), progress("lib-work-2", 2, { kind: "matched", value: CANDIDATE })], nextCursor: null }]);
    expect(now.lookup.remaining).toBe(2);
    await act(async () => { await now.openResults(); });
    expect(listed()).toHaveLength(2);
    expect(within(list()).getByRole("status")).toHaveTextContent("2 / 2");
    expect(now.open).toBe(false);
  });

  it("lib_b33b_new_request_shows_rows_and_rolls_back_without_touching_older_rows", async () => {
    // R5-7: the panel of the one work stays empty; the older rows wait on the page 刮削.
    let rejectSecond: (error: Error) => void = () => undefined;
    const works = [work(1), work(2)];
    const h = makePort({
      preview: (_input, callIndex) => callIndex === 0
        ? Promise.resolve({ jobId: JOB })
        : new Promise<{ jobId: string }>((_resolve, reject) => { rejectSecond = reject; }),
    });
    render(<Harness port={h.port} works={works} extra={work(3)} />);
    fireEvent.click(screen.getByText("start"));
    await waitFor(() => expect(h.previewInputs).toHaveLength(1));
    act(() => {
      h.emit({ sessionId: "session", jobId: JOB, folderId: "lib-work-1", attempt: 1, stage: "cover", detail: DETAIL });
    });
    expect(await screen.findByText("ABC-123 · 正式标题")).toBeVisible();

    fireEvent.click(screen.getByText("start-extra"));
    const panel = screen.getByRole("complementary", { name: "刮削预览" });
    await waitFor(() => expect(h.previewInputs).toHaveLength(2));
    expect(h.previewInputs[1]).toMatchObject({
      placement: "front",
      folderIds: ["lib-work-3"],
    });
    expect(panel.querySelectorAll(".mp-scrape-row")[0]).toHaveTextContent("影库示例作品 3");
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
    });
    await act(async () => {
      rejectSecond(new Error("refused"));
      await Promise.resolve();
    });
    await waitFor(() => expect(within(panel).getByText("操作失败，请重试")).toBeVisible());
    expect(panel.querySelectorAll(".mp-scrape-row")).toHaveLength(0);
    expect(panel.querySelector("header [role=status]")).toBeEmptyDOMElement();
    expect(within(panel).queryByRole("checkbox")).toBeNull();
    expect(panel.querySelector("footer")!.querySelectorAll("button")).toHaveLength(1);
    expect(panel.querySelector("footer button")).toHaveTextContent("关闭");
    expect(screen.queryByText("影库示例作品 3")).toBeNull();
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();

    fireEvent.click(panel.querySelector<HTMLButtonElement>("footer button")!);
    act(() => {
      h.emit(progress("lib-work-2", 1, { kind: "matched", value: CANDIDATE }));
    });
    expect(now.lookup).toMatchObject({ running: false, remaining: 2 });
    const rows = listed();
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("ABC-123 · 正式标题");
    expect(rows[0]).toHaveTextContent("匹配");
  });

  it("lib_b33b_scrape_all_joins_and_adds_only_missing_at_the_back", async () => {
    const works = [work(1), work(2)];
    const h = makePort({
      worksPages: [{ works: [work(1), work(2), work(3)], nextCursor: null, total: 3 }],
    });
    render(<Harness port={h.port} works={works} />);
    fireEvent.click(screen.getByText("start"));
    await waitFor(() => expect(h.previewInputs).toHaveLength(1));
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
    });
    await screen.findByText("匹配");

    fireEvent.click(screen.getByText("start-all"));
    await waitFor(() => expect(h.previewInputs).toHaveLength(2));
    expect(h.previewInputs[1]).toMatchObject({
      placement: "back",
      folderIds: ["lib-work-3"],
    });
    expect(listed()).toHaveLength(3);
    expect(now.open).toBe(false);
    expect(screen.getByText("匹配")).toBeVisible();
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();
  });

  it("lib_b33c_at_most_fifty_works_are_named_failed_first", async () => {
    const ops: LibraryWriteOp[] = Array.from({ length: 2000 }, (_, index) => {
      const step: LibraryWriteOp["step"] = index >= 1995 ? "failed" : index < 10 ? "upload" : "organize";
      return {
        opId: `op-${index}`,
        folderId: `lib-work-${index + 1}`,
        step,
        error: step === "failed" ? "network_failed" : null,
      };
    });
    const h = makePort({ ops });
    render(<Harness port={h.port} works={[]} />);
    await waitFor(() => expect(now.progressRows).toHaveLength(50));
    expect(now.progressRows.slice(0, 5).every((row) => row.state === "failed")).toBe(true);
    expect(now.progressRows.slice(5, 15).every((row) => row.state === "writing")).toBe(true);
    expect(now.progressRows.slice(15).every((row) => row.state === "queued")).toBe(true);
    expect(now.progressHidden).toBe(1_950);
    expect(now.unfinished).toHaveLength(2_000);
  });
});

describe("LIB-B67 writes beside results that wait", () => {
  async function writeOne(options: FakePortOptions = {}) {
    const h = makePort(options);
    await startSelected(h, [work(1), work(2)]);
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-2", 1, { kind: "not_found" }));
    });
    await screen.findByText("匹配");
    return h;
  }

  it("lib_b67_a_running_and_a_failed_write_are_told_apart_from_results_that_wait", async () => {
    let accept: () => void = () => undefined;
    const ops: LibraryWriteOp[] = [];
    const h = await writeOne({ ops });
    vi.mocked(h.port.scrapeCommit).mockImplementation(() => new Promise((resolve) => { accept = () => resolve({ opIds: ["op-1"] }); }));
    fireEvent.click(screen.getByRole("button", { name: "写入云盘" }));
    expect(now.writeProgress).toEqual({ running: true, done: 0, total: 1 });

    ops.push({ opId: "op-1", folderId: "lib-work-1", step: "failed", error: "network_failed" });
    await act(async () => { accept(); });
    await waitFor(() => expect(now.unfinished).toHaveLength(1));
    expect(now.writeProgress.running).toBe(false);
    // The result that waits stays.
    expect(now.lookup).toMatchObject({ visible: true, running: false, remaining: 1 });
  });

  it("lib_b67_a_finished_write_leaves_the_results_that_wait", async () => {
    await writeOne();
    fireEvent.click(screen.getByRole("button", { name: "写入云盘" }));
    await waitFor(() => expect(now.writeProgress).toEqual({ running: false, done: 1, total: 1 }));
    expect(now.lookup).toMatchObject({ visible: true, remaining: 1 });
    expect(now.unfinished).toEqual([]);
  });

  it("lib_b71_a_finished_lookup_keeps_its_total_after_a_partial_write", async () => {
    const works = [work(1), work(2), work(3), work(4), work(5)];
    const h = makePort();
    await startSelected(h, works);
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-2", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-3", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-4", 1, { kind: "not_found" }));
      h.emit(progress("lib-work-5", 1, { kind: "not_found" }));
    });
    await waitFor(() => expect(list()).toHaveTextContent("5 / 5"));
    expect(now.lookup).toMatchObject({ visible: true, done: 5, total: 5 });
    expect(now.lookup.matched).toBe(3);
    expect(now.lookup.running).toBe(false);
    expect(now.lookup.remaining).toBe(5);
    expect(now.lookup.dropCount).toBe(3);

    // Read the results, write 2 of the 3 matched works, leaving 3 works unwritten.
    h.setStatus({ jobId: JOB, total: 5, done: 5, matched: 3, waiting: 0 });
    h.setResultPages([{ rows: works.map((item, idx) => progress(item.folderId, 1, idx < 3 ? { kind: "matched", value: CANDIDATE } : { kind: "not_found" })), nextCursor: null }]);
    await act(async () => { await now.openResults(); });
    fireEvent.click(within(list()).getByRole("checkbox", { name: /影库示例作品 3/ }));
    fireEvent.click(within(list()).getByRole("button", { name: "写入云盘" }));

    // LIB-B71: 3 results wait; the look-up keeps its total (5).
    expect(now.lookup.remaining).toBe(3);
    await waitFor(() => expect(now.writeProgress).toEqual({ running: false, done: 2, total: 2 }));
    expect(now.lookup).toMatchObject({ visible: true, done: 5, total: 5 });
    expect(now.lookup.running).toBe(false);
    expect(now.lookup.remaining).toBe(3);
    // 5 / 5 counts the written works, so 已匹配 does as well.
    expect(now.lookup.matched).toBe(3);
    expect(now.lookup.dropCount).toBe(1);
    expect(listed()).toHaveLength(3);
    expect(within(list()).getByText(/影库示例作品 3/)).toBeVisible();
    expect(within(list()).queryByText(/影库示例作品 1/)).toBeNull();
  });

  it("lib_b71_results_that_wait_are_dropped_with_one_request", async () => {
    const works = [work(1), work(2), work(3)];
    const h = makePort();
    await startSelected(h, works);
    act(() => {
      h.emit(progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-2", 1, { kind: "matched", value: CANDIDATE }));
      h.emit(progress("lib-work-3", 1, { kind: "not_found" }));
    });
    await waitFor(() => expect(list()).toHaveTextContent("3 / 3"));
    expect(now.lookup).toMatchObject({ visible: true, running: false, remaining: 3, dropCount: 2 });
    expect(h.port.scrapeCancel).not.toHaveBeenCalled();
    act(() => { void now.stopPreview(); });
    expect(now.lookup).toMatchObject({ visible: false, remaining: 0, dropCount: 0 });
    expect(listed()).toHaveLength(0);
    await flush();
    expect(h.port.scrapeCancel).toHaveBeenCalledTimes(1);
    expect(h.port.scrapeCancel).toHaveBeenCalledWith({ expectedSessionId: "session", jobId: JOB });
  });

  it("lib_b67_a_refused_write_does_not_look_like_a_running_one", async () => {
    const h = await writeOne();
    vi.mocked(h.port.scrapeCommit).mockRejectedValue({ code: "network_failed" });
    h.setResultPages([{ rows: [progress("lib-work-1", 1, { kind: "matched", value: CANDIDATE })], nextCursor: null }]);
    fireEvent.click(screen.getByRole("button", { name: "写入云盘" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("操作失败，请重试");
    expect(now.writeProgress.running).toBe(false);
    expect(now.unfinished).toEqual([]);
  });
});

describe("UX-01 on the background job", () => {
  it("ux_01_stop_drops_the_job_in_the_same_frame_and_rolls_back_with_a_page_error", async () => {
    const works = [work(1), work(2)];
    let rejectCancel: (error: Error) => void = () => undefined;
    const h = makePort({ cancel: () => new Promise<void>((_resolve, reject) => { rejectCancel = reject; }) });
    await startSelected(h, works);
    act(() => { void now.stopPreview(); });

    // UX-01: the look-up is gone before the backend answers.
    expect(h.port.scrapeCancel).toHaveBeenCalledTimes(1);
    expect(now.lookup).toMatchObject({ visible: false, running: false });
    expect(listed()).toHaveLength(0);

    await act(async () => {
      rejectCancel(new Error("refused"));
      await Promise.resolve();
    });
    expect(await screen.findByRole("alert")).toHaveTextContent("操作失败，请重试");
    expect(now.lookup).toMatchObject({ visible: true, running: true, total: 2 });
    expect(listed()).toHaveLength(2);
    expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull();
  });
});
