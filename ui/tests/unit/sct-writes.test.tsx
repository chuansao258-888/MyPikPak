// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  LibraryPort, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeEvent, ScrapeOutcome, WriteProgress,
} from "../../src/domain/library";
import { useScrapeJob } from "./support/scrapeJob";

const HIT: ScrapeCandidate = { candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "示例", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: ["cover"] };
const MATCHED: ScrapeOutcome = { kind: "matched", value: HIT };

const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "unscraped", visible: true, code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`,
  releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
});
const list = (count: number) => Array.from({ length: count }, (_, index) => work(`w${index}`));
const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });

/** The rules of the core for one look-up: a refusal comes before anything is taken, a failed write stays as an open one. */
function makeCore() {
  const emit: { look?: (event: ScrapeEvent) => void; write?: (event: WriteProgress) => void } = {};
  const held = new Set<string>();
  let ops: LibraryWriteOp[] = [];
  const refuse = new Set<string>();
  const fail = new Map<string, string>();
  const moved = new Map<string, string>();
  const commits: string[][] = [];
  const gates: Array<() => void> = [];
  let gated = false;
  let gone = false;
  let jobId = "job";
  const event = (folderId: string, step: LibraryWriteOp["step"], error: string | null = null) =>
    emit.write?.({ sessionId: "s", jobId, opId: `op-${folderId}`, folderId: step === "organize" ? folderId : moved.get(folderId) ?? folderId, step, error });
  const port = {
    onScrapeProgress: async (handler: (value: ScrapeEvent) => void) => { emit.look = handler; return () => { delete emit.look; }; },
    onWriteProgress: async (handler: (value: WriteProgress) => void) => { emit.write = handler; return () => { delete emit.write; }; },
    writeOpsList: vi.fn(async () => ops.map((op) => ({ ...op }))),
    scrapeStatus: vi.fn(async () => { throw { code: "operation_not_found" }; }),
    scrapeResults: vi.fn(async () => {
      if (gone) throw { code: "operation_not_found" };
      return { rows: [...held].map((folderId) => ({ sessionId: "s", jobId, folderId, attempt: 1, outcome: MATCHED })), nextCursor: null };
    }),
    scrapePreview: vi.fn(async (_input: { folderIds: string[]; placement: string }) => ({ jobId })),
    scrapeRetry: vi.fn(async () => undefined),
    scrapeChoose: vi.fn(async () => undefined),
    scrapeCancel: vi.fn(async () => undefined),
    scrapeCommit: vi.fn(async ({ folderIds }: { folderIds: string[] }) => {
      commits.push([...folderIds]);
      if (gated) await new Promise<void>((resolve) => { gates.push(resolve); });
      if (gone) throw { code: "operation_not_found" };
      if (folderIds.some((id) => refuse.has(id))) throw { code: "source_changed" };
      folderIds.forEach((id) => held.delete(id));
      let error: string | undefined;
      for (const [index, id] of folderIds.entries()) {
        event(id, "organize");
        const code = fail.get(id);
        if (!code) { event(id, "done"); continue; }
        error ??= code;
        ops.push({ opId: `op-${id}`, folderId: moved.get(id) ?? id, step: "upload", error: code });
        event(id, "upload", code);
        if (code !== "drive_space_full") continue;
        for (const rest of folderIds.slice(index + 1)) ops.push({ opId: `op-${rest}`, folderId: rest, step: "organize", error: null });
        break;
      }
      if (error) throw { code: error };
      return { opIds: folderIds.map((id) => `op-${id}`) };
    }),
    writeRetry: vi.fn(async ({ opId }: { opId: string }) => {
      const op = ops.find((item) => item.opId === opId)!;
      ops = ops.filter((item) => item !== op);
      emit.write?.({ sessionId: "s", jobId: opId, opId, folderId: op.folderId, step: "done", error: null });
    }),
    writeDiscard: vi.fn(async ({ opId }: { opId: string }) => { ops = ops.filter((op) => op.opId !== opId); }),
    workDetails: vi.fn(async ({ folderIds }: { folderIds: string[] }) => folderIds.map((folderId) => ({ ...work(folderId), title: `名称 ${folderId}` }))),
  };
  return {
    port: port as unknown as LibraryPort, calls: port, commits, refuse, fail, moved, held,
    addOp: (op: LibraryWriteOp) => { ops.push(op); },
    match(ids: string[], attempt = 1) {
      for (const folderId of ids) {
        held.add(folderId);
        emit.look?.({ sessionId: "s", jobId, folderId, attempt, outcome: MATCHED });
      }
    },
    look: (value: { folderId: string; attempt?: number; outcome: ScrapeOutcome }) => emit.look?.({ sessionId: "s", jobId, ...value }),
    gate() { gated = true; },
    async open() { const [next] = gates.splice(0, 1); await act(async () => { next!(); }); await flush(); },
    ungate() { gated = false; },
    jobIsGone() { gone = true; },
    nextJob(id: string) { jobId = id; },
  };
}

function mount(core: ReturnType<typeof makeCore>, reload = vi.fn(async () => undefined)) {
  const view = renderHook(() => useScrapeJob(core.port, "s", reload));
  const states = () => Object.fromEntries([...view.result.current.writes].map(([id, entry]) => [id, entry.state]));
  const count = (state: string) => Object.values(states()).filter((value) => value === state).length;
  return { ...view, job: () => view.result.current, states, count, reload };
}

async function matched(count: number) {
  const core = makeCore();
  const page = mount(core);
  const works = list(count);
  await act(async () => { await page.job().startPreview(works); });
  act(() => core.match(works.map((item) => item.folderId)));
  expect(page.job().writable).toHaveLength(count);
  return { core, ...page, works, ids: works.map((item) => item.folderId) };
}

beforeEach(() => sessionStorage.clear());
afterEach(cleanup);

it("sct_4_stop_before_the_core_answered", async () => {
  const core = makeCore();
  let answer!: (value: { jobId: string }) => void;
  core.calls.scrapePreview.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
  const page = mount(core);
  act(() => { void page.job().startPreview(list(1)); });
  await flush();
  expect(page.job().lookup.running).toBe(true);
  await act(async () => { await page.job().stopPreview(); });
  expect(page.job().lookup).toMatchObject({ visible: false, running: false });
  expect(page.job().rows).toEqual([]);
  await act(async () => answer({ jobId: "late" }));
  expect(core.calls.scrapeCancel).toHaveBeenCalledWith(expect.objectContaining({ jobId: "late" }));
});

it("sct_8_answer_of_the_old_session_leaves_the_new_one_alone", async () => {
  const core = makeCore();
  let answer!: (value: { jobId: string }) => void;
  core.calls.scrapePreview.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
  const old = mount(core);
  act(() => { void old.job().startPreview(list(1)); });
  await flush();
  old.unmount();
  const next = mount(core);
  await act(async () => { await next.job().startPreview([work("new")]); });
  act(() => { core.match(["new"]); next.job().leaveOut("new"); });
  const saved = sessionStorage.getItem("mypikpak:library:scrape-skipped");
  expect(saved).toContain("new");
  await act(async () => answer({ jobId: "old" }));
  expect(next.job().rows).toMatchObject([{ work: { folderId: "new" }, skipped: true }]);
  expect(sessionStorage.getItem("mypikpak:library:scrape-skipped")).toBe(saved);
  expect(core.calls.scrapeCancel).not.toHaveBeenCalled();
});

it("sct_4_refused_stop_keeps_what_came_meanwhile", async () => {
  const { core, job } = await matched(1);
  let reject!: (reason: Error) => void;
  core.calls.scrapeCancel.mockImplementationOnce(() => new Promise<undefined>((_resolve, fail) => { reject = fail; }));
  act(() => { void job().stopPreview(); });
  act(() => core.match(["later"]));
  await act(async () => reject(new Error("refused")));
  await flush();
  expect(job().rows.map((row) => row.work.folderId)).toContain("later");
  expect(core.calls.scrapeResults).toHaveBeenCalled();
});

it("sct_8_order_after_a_reload", async () => {
  const core = makeCore();
  core.calls.scrapeStatus.mockImplementation((async () => ({ jobId: "job", total: 2, done: 1, waiting: 1, matched: 1 })) as never);
  let answer!: (value: { rows: Array<{ sessionId: string; jobId: string; folderId: string; attempt: number; outcome: ScrapeOutcome }>; nextCursor: null }) => void;
  core.calls.scrapeResults.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
  const page = mount(core);
  await flush();
  act(() => { void page.job().loadResults(); });
  await flush();
  act(() => core.match(["w1"]));
  await act(async () => answer({ rows: ["w0", "w1"].map((folderId) => ({ sessionId: "s", jobId: "job", folderId, attempt: 1, outcome: MATCHED })), nextCursor: null }));
  expect(page.job().rows.map((row) => row.work.folderId)).toEqual(["w0", "w1"]);
});

it("sct_3a_left_out_ends_with_its_look_up", async () => {
  const { core, job } = await matched(1);
  act(() => job().leaveOut("w0"));
  await act(async () => { await job().stopPreview(); });
  core.nextJob("new-job");
  await act(async () => { await job().startPreview(list(1)); });
  act(() => core.match(["w0"]));
  await act(async () => { await job().loadResults(); });
  expect(job().writable).toHaveLength(1);
});

it("lc102_the_page_opened_during_the_last_write_reports_no_failure", async () => {
  const { core, job, ids, states } = await matched(1);
  core.gate();
  act(() => { void job().commitWorks(ids); });
  await flush();
  // The core ends a look-up when the write takes its last result.
  core.calls.scrapeResults.mockImplementation(async () => { throw { code: "operation_not_found" }; });
  await act(async () => { await job().loadResults(); });
  expect(job().error).toBe("");
  expect(states()).toEqual({ w0: "writing" });
  await core.open();
  expect(job().error).toBe("");
  expect(job().writeProgress).toMatchObject({ done: 1, total: 1 });
});

it("sct_4_looked_up_again_leaves_the_batch", async () => {
  const { core, job, ids } = await matched(15);
  core.gate();
  act(() => { void job().commitWorks(ids); });
  core.calls.scrapePreview.mockRejectedValueOnce(new Error("refused"));
  await act(async () => { await job().startPreview([work("w14")]); });
  expect(job().writeProgress.total).toBe(15);
  await act(async () => { await job().startPreview([work("w14")]); });
  expect(job().writeProgress.total).toBe(14);
  await core.open();
  await core.open();
  expect(job().writeProgress).toMatchObject({ done: 14, total: 14 });
});

it("sct_4_the_last_write_does_not_end_a_look_up_that_reads_its_list", async () => {
  const { core, job, ids } = await matched(2);
  let page!: (value: { works: LibraryWork[]; nextCursor: null }) => void;
  Object.assign(core.port, { worksPage: vi.fn(() => new Promise((resolve) => { page = resolve; })) });
  core.gate();
  act(() => { void job().commitWorks(ids); });
  act(() => { void job().startPreview(); });
  await flush();
  await core.open();
  await flush();
  expect(job().lookup).toMatchObject({ visible: true, running: true });
  await act(async () => page({ works: [work("w9")], nextCursor: null }));
  expect(core.calls.scrapePreview).toHaveBeenLastCalledWith(expect.objectContaining({ folderIds: ["w9"], placement: "back" }));
  expect(job().rows.map((row) => row.work.folderId)).toEqual(["w9"]);
});

it("sct_5_all_ends_with_the_session", async () => {
  for (const action of ["retryAllOps", "discardAllOps"] as const) {
    const core = makeCore();
    core.addOp({ opId: "one", folderId: "one", step: "upload", error: "failed" });
    core.addOp({ opId: "two", folderId: "two", step: "upload", error: "failed" });
    let finish!: () => void;
    const call = action === "retryAllOps" ? core.calls.writeRetry : core.calls.writeDiscard;
    call.mockImplementationOnce(() => new Promise<void>((resolve) => { finish = resolve; }));
    const page = mount(core);
    await flush();
    act(() => { void page.job()[action](); });
    page.unmount();
    await act(async () => finish());
    expect(call).toHaveBeenCalledTimes(1);
  }
});

describe("SCT-4 writes", () => {
  it("sct_4a_works_go_in_groups_of_ten_and_ready_ones_join_the_run", async () => {
    const { core, job, ids, count, reload } = await matched(25);
    core.gate();
    act(() => { void job().commitWorks(ids.slice(0, 22)); });
    expect(count("writing")).toBe(10);
    expect(count("waiting")).toBe(12);
    expect(job().rows.map((row) => row.work.folderId)).toEqual(ids.slice(22));
    expect(core.commits).toEqual([ids.slice(0, 10)]);
    act(() => { void job().commitWorks(ids.slice(22)); });
    await core.open();
    await core.open();
    expect(core.commits).toEqual([ids.slice(0, 10), ids.slice(10, 20), ids.slice(20)]);
    expect(reload).not.toHaveBeenCalled();
    await core.open();
    expect(count("written")).toBe(25);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(job()).toMatchObject({ error: "", writable: [], unfinished: [] });
    expect(job().writeProgress).toMatchObject({ running: false, done: 25, total: 25 });
    // As in the core: a look-up without works has ended; what was written stays listed.
    expect(job().lookup.visible).toBe(false);
  });

  it("sct_4b_stop_lets_the_running_group_end_and_gives_the_waiting_works_back_to_their_places", async () => {
    const { core, job, ids, states, count } = await matched(15);
    core.gate();
    act(() => { void job().commitWorks(ids.filter((id) => id !== "w12")); });
    act(() => job().stopWriting());
    expect(count("waiting")).toBe(0);
    expect(count("writing")).toBe(10);
    expect(job().rows.map((row) => row.work.folderId)).toEqual(["w10", "w11", "w12", "w13", "w14"]);
    expect(job().writable).toHaveLength(5);
    await core.open();
    expect(core.commits).toHaveLength(1);
    expect(states()).toEqual(Object.fromEntries(ids.slice(0, 10).map((id) => [id, "written"])));
    expect(job().lookup).toMatchObject({ visible: true, total: 15 });
  });

  it("sct_4b_a_lack_of_space_stops_by_itself", async () => {
    const { core, job, ids, count } = await matched(25);
    core.fail.set("w3", "drive_space_full");
    await act(async () => { await job().commitWorks(ids); });
    expect(core.commits).toHaveLength(1);
    expect(count("written")).toBe(3);
    expect(job().unfinished.map((op) => op.folderId)).toEqual(ids.slice(3, 10));
    expect(job().unfinished[0]!.error).toBe("drive_space_full");
    expect(job().writable.map((row) => row.work.folderId)).toEqual(ids.slice(10));
    expect(job().writeProgress.running).toBe(false);
  });

  it("sct_4c_one_refused_work_does_not_hold_up_the_others_and_is_looked_up_again", async () => {
    const { core, job, ids, count } = await matched(25);
    core.refuse.add("w13");
    await act(async () => { await job().commitWorks(ids); });
    expect(core.commits.map((group) => group.length)).toEqual([10, 10, ...Array(10).fill(1), 5]);
    expect(count("written")).toBe(24);
    expect(job().rows).toMatchObject([{ work: { folderId: "w13" }, refused: "source_changed" }]);
    expect(job().writable).toEqual([]);
    act(() => { job().closePanel(); });
    core.nextJob("job");
    await act(async () => { await job().retryPreview(["w13"]); });
    await flush();
    expect(core.calls.scrapeRetry).not.toHaveBeenCalled();
    expect(core.calls.scrapePreview).toHaveBeenLastCalledWith(expect.objectContaining({ folderIds: ["w13"], placement: "front" }));
    expect(job().open).toBe(false);
    act(() => core.match(["w13"], 2));
    expect(job().writable).toHaveLength(1);
  });

  it("sct_4d_twenty_nine_written_and_one_failed_are_never_offered_again", async () => {
    const { core, job, ids, count } = await matched(30);
    core.fail.set("w17", "network_failed");
    await act(async () => { await job().commitWorks(ids); });
    expect(core.commits).toHaveLength(3);
    expect(count("written")).toBe(29);
    expect(job().unfinished).toMatchObject([{ folderId: "w17", error: "network_failed" }]);
    expect(job().rows).toEqual([]);
    expect(job().writable).toEqual([]);
    expect(job().error).not.toBe("");
  });

  it("sct_4d_a_failed_write_of_a_moved_video_is_not_taken_for_a_written_work", async () => {
    const { core, job, ids, states } = await matched(2);
    core.moved.set("w1", "new-folder");
    core.fail.set("w1", "network_failed");
    await act(async () => { await job().commitWorks(ids); });
    expect(states()).toEqual({ w0: "written" });
    expect(job().unfinished).toMatchObject([{ folderId: "new-folder" }]);
  });

  it("sct_4d_works_are_not_offered_while_the_core_does_not_say_what_became_of_them", async () => {
    const { core, job, ids, count } = await matched(12);
    core.calls.scrapeCommit.mockRejectedValueOnce({ code: "ipc_failed" });
    core.calls.scrapeResults.mockRejectedValue({ code: "ipc_failed" });
    await act(async () => { await job().commitWorks(ids); });
    expect(job().writable.map((row) => row.work.folderId)).toEqual(["w10", "w11"]);
    expect(count("writing")).toBe(10);
    expect(job().error).not.toBe("");
    core.calls.scrapeResults.mockReset().mockImplementation(async () => ({
      rows: [...core.held].map((folderId) => ({ sessionId: "s", jobId: "job", folderId, attempt: 1, outcome: MATCHED })), nextCursor: null,
    }));
    await act(async () => { await job().refreshOps(); });
    expect(count("writing")).toBe(0);
    expect(job().writable).toHaveLength(12);
  });

  it("sct_4d_a_look_up_that_is_gone_offers_and_claims_nothing", async () => {
    const { core, job, ids, states } = await matched(12);
    core.jobIsGone();
    await act(async () => { await job().commitWorks(ids); });
    expect(states()).toEqual({});
    expect(job().rows).toEqual([]);
    expect(job().lookup.visible).toBe(false);
    expect(job().error).not.toBe("");
  });

  it("sct_4e_looking_up_choosing_leaving_out_and_retrying_go_on_beside_the_writes", async () => {
    const { core, job, ids, states } = await matched(3);
    core.gate();
    act(() => { void job().commitWorks(["w0"]); });
    expect(job().busy).toBe(false);
    await act(async () => { await job().startPreview([work("new"), work("lost")]); });
    act(() => {
      core.look({ folderId: "new", outcome: { kind: "ambiguous", value: [HIT, { ...HIT, candidateId: "two" }] } });
      core.look({ folderId: "lost", outcome: { kind: "not_found" } });
    });
    await act(async () => { await job().chooseCandidate(job().rows[0]!, HIT); });
    await act(async () => { await job().retryPreview(["lost"]); });
    act(() => job().leaveOut(ids[2]!));
    expect(core.calls.scrapeChoose).toHaveBeenCalledTimes(1);
    expect(core.calls.scrapeRetry).toHaveBeenCalledTimes(1);
    expect(job().writable.map((row) => row.work.folderId)).toEqual(["new", "w1"]);
    expect(states()).toEqual({ w0: "writing" });
    // D3: a stop of the look-up is not taken while a work is being written.
    await act(async () => { await job().stopPreview(); });
    expect(core.calls.scrapeCancel).not.toHaveBeenCalled();
    await core.open();
    expect(states()).toEqual({ w0: "written" });
    expect(job().rows).toHaveLength(4);
  });
});

describe("D3 the ledger", () => {
  it("sct_d3_a_retried_unfinished_write_ends_as_written_also_after_a_restart", async () => {
    const core = makeCore();
    core.addOp({ opId: "op-old", folderId: "old", step: "upload", error: "network_failed" });
    const { job, states } = mount(core);
    await flush();
    expect(job().unfinished).toHaveLength(1);
    await act(async () => { await job().retryOp("op-old"); });
    expect(job().unfinished).toEqual([]);
    expect(states()).toEqual({ old: "written" });
  });

  it("sct_d3_a_discarded_unfinished_write_leaves", async () => {
    const { core, job, ids, states } = await matched(1);
    core.fail.set("w0", "network_failed");
    await act(async () => { await job().commitWorks(ids); });
    await act(async () => { await job().discardOp("op-w0"); });
    expect(states()).toEqual({});
    expect(job().unfinished).toEqual([]);
  });

  it("sct_d3_a_new_look_up_empties_the_ledger_and_a_work_that_is_looked_up_again_leaves_it", async () => {
    const { core, job, states } = await matched(3);
    await act(async () => { await job().commitWorks(["w0", "w1"]); });
    expect(states()).toEqual({ w0: "written", w1: "written" });
    await act(async () => { await job().startPreview([work("w0")]); });
    expect(states()).toEqual({ w1: "written" });
    core.nextJob("job-2");
    await act(async () => { await job().startPreview([work("other")]); });
    expect(states()).toEqual({});
  });

  it("sct_d3_a_refused_look_up_puts_the_written_work_back", async () => {
    const { core, job, states } = await matched(2);
    await act(async () => { await job().commitWorks(["w0"]); });
    core.calls.scrapePreview.mockRejectedValueOnce({ code: "ipc_failed" });
    await act(async () => { await job().startPreview([work("w0")]); });
    expect(states()).toEqual({ w0: "written" });
    expect(job().rows.map((row) => row.work.folderId)).toEqual(["w1"]);
  });
});

describe("D4 works that are left out", () => {
  it("sct_d4_a_left_out_work_is_never_written_and_a_new_look_up_takes_it_in_again", async () => {
    const { core, job, ids } = await matched(3);
    act(() => job().leaveOut("w1"));
    expect(job().rows[1]).toMatchObject({ skipped: true, checked: true });
    await act(async () => { await job().commitWorks(ids); });
    expect(core.commits).toEqual([["w0", "w2"]]);
    act(() => job().restore("w1"));
    expect(job().writable).toHaveLength(1);
    act(() => job().leaveOut("w1"));
    await act(async () => { await job().startPreview([work("w1")]); });
    act(() => core.match(["w1"], 2));
    expect(job().writable).toHaveLength(1);
  });

  it("sct_8_after_a_reload_of_the_window_the_results_and_the_left_out_works_are_there", async () => {
    const { core, job, ids, unmount } = await matched(3);
    act(() => job().leaveOut("w1"));
    unmount();
    core.calls.scrapeStatus.mockImplementation((async () => ({ jobId: "job", total: 4, done: 3, waiting: 1, matched: 3 })) as never);
    const next = mount(core);
    await flush();
    expect(next.job().lookup).toMatchObject({ visible: true, running: true, total: 4, done: 3 });
    await act(async () => { await next.job().openResults(); });
    expect(next.job().rows.map((row) => row.work.title)).toEqual(ids.map((id) => `名称 ${id}`));
    expect(next.job().writable.map((row) => row.work.folderId)).toEqual(["w0", "w2"]);
    // A work that was still being looked up joins with its result.
    act(() => core.match(["late"]));
    expect(next.job().rows).toHaveLength(4);
  });

  it("sct_8_the_works_of_another_look_up_are_not_left_out", async () => {
    const { core, job, unmount } = await matched(1);
    act(() => job().leaveOut("w0"));
    unmount();
    core.nextJob("job-2");
    const next = mount(core);
    await act(async () => { await next.job().startPreview(list(1)); });
    act(() => core.match(["w0"]));
    expect(next.job().writable).toHaveLength(1);
  });
});

it("sct_8_a_change_of_account_sends_no_further_group", async () => {
  const { core, job, ids, unmount } = await matched(25);
  core.gate();
  act(() => { void job().commitWorks(ids); });
  unmount();
  await core.open();
  expect(core.commits).toHaveLength(1);
});

it("sct_names_a_work_without_number_and_title_takes_the_name_of_its_folder_once", async () => {
  const core = makeCore();
  core.addOp({ opId: "op-old", folderId: "old", step: "upload", error: null });
  core.calls.workDetails.mockImplementation((async () => [{ ...work("old"), code: null, title: null }]) as never);
  const folderName = vi.fn(async () => "文件夹甲");
  const { result } = renderHook(() => useScrapeJob(core.port, "s", async () => undefined, [], undefined, folderName));
  await flush();
  await act(async () => { await result.current.loadResults(); });
  act(() => result.current.nameVisible(["old"]));
  act(() => result.current.nameVisible(["old"]));
  await flush();
  expect(folderName).toHaveBeenCalledTimes(1);
  expect(result.current.names.get("old")).toMatchObject({ folderId: "old", folderName: "文件夹甲" });
});

it("sct_names_the_name_of_a_folder_does_not_replace_a_title_that_came_meanwhile", async () => {
  const core = makeCore();
  core.addOp({ opId: "op-old", folderId: "old", step: "upload", error: null });
  core.calls.workDetails.mockImplementation((async () => [{ ...work("old"), code: null, title: null }]) as never);
  let answer = (_: string) => undefined as void;
  const folderName = vi.fn(() => new Promise<string>((resolve) => { answer = resolve; }));
  const { result } = renderHook(() => useScrapeJob(core.port, "s", async () => undefined, [], undefined, folderName));
  await flush();
  await act(async () => { await result.current.loadResults(); });
  act(() => result.current.nameVisible(["old"]));
  const names = result.current.names as Map<string, LibraryWork>;
  names.set("old", { ...names.get("old")!, title: "后来的标题" });
  await act(async () => { answer("文件夹甲"); });
  expect(result.current.names.get("old")).toMatchObject({ title: "后来的标题", folderName: "文件夹甲" });
});

it("sct_names_ids_are_asked_in_pages_of_five_hundred", async () => {
  const core = makeCore();
  for (let index = 0; index < 1_100; index += 1) core.addOp({ opId: `op-${index}`, folderId: `f${index}`, step: "upload", error: null });
  const { job } = mount(core);
  await flush();
  await act(async () => { await job().loadResults(); });
  expect(core.calls.workDetails.mock.calls.map(([input]) => input.folderIds.length)).toEqual([500, 500, 100]);
  expect(job().names.size).toBe(1_100);
});
