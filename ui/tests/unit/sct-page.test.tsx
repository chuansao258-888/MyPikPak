// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createElement, type ComponentProps } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LibraryPort, LibraryWriteOp, ScrapeCandidate, ScrapeEvent, ScrapeOutcome, ScrapeProgress } from "../../src/domain/library";
import { SpaceNoticeContext } from "../../src/components/SpaceNotice";
import { ScrapeJobContext, ScrapeJobHost, createScrapeJobStore } from "../../src/features/library/scrapeJob";
import { ScrapePage } from "../../src/features/library/scrapePage/ScrapePage";
import { queuePort, renderApp, tasksFor, waitForFiles } from "./stage-i-behavior-helpers";

const renders = vi.hoisted(() => new Map<string, number>());
vi.mock("../../src/components/TaskRow", async (load) => {
  const actual = await load<typeof import("../../src/components/TaskRow")>();
  return {
    TaskRow: (props: ComponentProps<typeof actual.TaskRow>) => {
      renders.set(props.taskId, (renders.get(props.taskId) ?? 0) + 1);
      return createElement(actual.TaskRow, props);
    },
  };
});

window.requestIdleCallback ??= (run) => { run({ didTimeout: false, timeRemaining: () => 0 }); return 0; };

afterEach(() => { cleanup(); sessionStorage.clear(); localStorage.clear(); renders.clear(); });

const HIT: ScrapeCandidate = { candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "示例版本一", cover: "dmm_official_hd", tags: 1, actors: 0, directors: 0, fields: ["cover"] };
const MATCHED: ScrapeOutcome = { kind: "matched", value: HIT };
const AMBIGUOUS: ScrapeOutcome = { kind: "ambiguous", value: [HIT, { ...HIT, candidateId: "two", title: "示例版本二" }] };
const NOT_FOUND: ScrapeOutcome = { kind: "not_found" };
const FAILED: ScrapeOutcome = { kind: "failed", value: "network_failed" };
const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });

function makePort({ results = {}, total, ops = [], job = true }: {
  results?: Record<string, ScrapeOutcome | null>; total?: number; ops?: LibraryWriteOp[]; job?: boolean;
} = {}) {
  const emit: { look?: (event: ScrapeEvent) => void } = {};
  let open = [...ops];
  const rows: ScrapeProgress[] = Object.entries(results).flatMap(([folderId, outcome]) =>
    outcome ? [{ sessionId: "s", jobId: "job", folderId, attempt: 1, outcome }] : []);
  const all = total ?? Object.keys(results).length;
  const port = {
    onScrapeProgress: async (handler: (event: ScrapeEvent) => void) => { emit.look = handler; return () => undefined; },
    onWriteProgress: async () => () => undefined,
    writeOpsList: vi.fn(async () => open),
    scrapeStatus: vi.fn(async () => {
      if (!job) throw { code: "operation_not_found" };
      return { jobId: "job", total: all, done: rows.length, matched: rows.filter((row) => row.outcome.kind === "matched").length, waiting: all - rows.length };
    }),
    scrapeResults: vi.fn(async ({ cursor, limit }: { cursor: string | null; limit: number }) => {
      const start = Number(cursor ?? 0);
      return { rows: rows.slice(start, start + limit), nextCursor: start + limit < rows.length ? String(start + limit) : null };
    }),
    scrapeRetry: vi.fn(async () => undefined),
    scrapeChoose: vi.fn(async () => undefined),
    scrapeCancel: vi.fn(async () => undefined),
    scrapeCommit: vi.fn(async ({ folderIds }: { folderIds: string[] }) => ({ opIds: folderIds.map((id) => `op-${id}`) })),
    writeRetry: vi.fn(async ({ opId }: { opId: string }) => { open = open.filter((op) => op.opId !== opId); }),
    writeDiscard: vi.fn(async ({ opId }: { opId: string }) => { open = open.filter((op) => op.opId !== opId); }),
    workDetails: vi.fn(async ({ folderIds }: { folderIds: string[] }) => folderIds.map((folderId) => ({
      folderId, code: null, manualCode: null, title: `作品 ${folderId}`, releaseDate: null, state: "unscraped",
    }))),
  };
  return { port: port as unknown as LibraryPort, calls: port, look: (event: Omit<ScrapeProgress, "sessionId" | "jobId">) => act(() => { emit.look!({ sessionId: "s", jobId: "job", ...event }); }) };
}

async function show(port: LibraryPort, { onGoToLibrary = () => undefined } = {}) {
  const store = createScrapeJobStore();
  const view = render(
    <ScrapeJobContext.Provider value={store}>
      <ScrapeJobHost store={store} libraryPort={port} sessionId="s" accountKey="a" />
      <SpaceNoticeContext.Provider value={{ openQuota: vi.fn(), refreshSpace: vi.fn(), shortfall: () => null }}>
        <div className="mp-content-scroll"><ScrapePage onGoToLibrary={onGoToLibrary} /></div>
      </SpaceNoticeContext.Provider>
    </ScrapeJobContext.Provider>,
  );
  await flush();
  await flush();
  return view;
}

const rows = () => screen.queryAllByRole("option");
const ids = () => rows().map((row) => row.getAttribute("data-task-id"));
const rowOf = (id: string) => rows().find((row) => row.getAttribute("data-task-id") === id)!;
const chip = (label: string) => within(screen.getByRole("group", { name: "刮削结果筛选" })).getByRole("button", { name: new RegExp(`^${label} `) });
const card = () => screen.getByRole("region", { name: "查找进度" });
const writeButton = () => within(card()).getByRole("button", { name: /^写入云盘/ });
const secondary = () => within(card()).getAllByRole("button").filter((button) => !/^写入云盘/.test(button.textContent ?? ""));
const press = (row: string, name: string) => fireEvent.click(within(rowOf(row)).getByRole("button", { name }));

const MIXED = { a: MATCHED, b: AMBIGUOUS, c: NOT_FOUND, d: FAILED, e: MATCHED };

describe("page 刮削", () => {
  it("sct_3_counts_equal_the_rows_of_every_chip", async () => {
    await show(makePort({ results: MIXED }).port);
    for (const [label, count] of [["全部", 5], ["可写入", 2], ["待选", 1], ["未匹配", 2], ["已写入", 0]] as const) {
      fireEvent.click(chip(label));
      expect(chip(label)).toHaveTextContent(`${label} ${count}`);
      expect(rows()).toHaveLength(count);
    }
    expect(screen.getByText("这一类没有作品")).toBeInTheDocument();
  });

  it("sct_3_matched_counts_written_works_beside_results_that_are_not_read_yet", async () => {
    // Ten matched; the list has five of them.
    const fake = makePort({ results: { a: MATCHED, b: MATCHED, c: MATCHED, d: MATCHED, e: MATCHED } });
    fake.calls.scrapeStatus.mockImplementation(async () => ({ jobId: "job", total: 12, done: 10, matched: 10, waiting: 2 }));
    await show(fake.port);
    expect(card()).toHaveTextContent("已匹配 10 部");
    fireEvent.click(rowOf("a"));
    fireEvent.click(writeButton());
    await flush();
    expect(card()).toHaveTextContent("已匹配 10 部");
  });

  it("sct_3b_order_and_a_row_does_not_move_while_it_is_looked_up", async () => {
    const fake = makePort({ results: MIXED });
    await show(fake.port);
    expect(ids()).toEqual(["a", "b", "c", "d", "e"]);
    fake.look({ folderId: "c", attempt: 2, outcome: MATCHED });
    fake.look({ folderId: "a", attempt: 2, stage: "cover" } as never);
    expect(ids()).toEqual(["a", "b", "c", "d", "e"]);
    expect(rowOf("c")).toHaveTextContent("匹配");
    expect(rowOf("a")).toHaveTextContent("正在匹配封面");
  });

  it("sct_8_the_names_of_works_that_arrive_by_events_are_read_together", async () => {
    const fake = makePort({ results: { a: MATCHED }, total: 4 });
    await show(fake.port);
    expect(fake.calls.workDetails).toHaveBeenCalledTimes(1);
    fake.look({ folderId: "b", attempt: 1, stage: "metadata" } as never);
    fake.look({ folderId: "c", attempt: 1, outcome: MATCHED });
    expect(rowOf("b")).toHaveTextContent("正在读取");
    expect(rowOf("b")).not.toHaveTextContent("未命名作品");
    await waitFor(() => expect(rowOf("b")).toHaveTextContent("作品 b"));
    expect(rowOf("c")).toHaveTextContent("作品 c");
    expect(fake.calls.workDetails.mock.calls.slice(1).map(([input]) => input.folderIds)).toEqual([["b", "c"]]);
  });

  it("sct_8_names_that_cannot_be_read_leave_no_row_being_read_and_none_is_asked_twice", async () => {
    const fake = makePort({ results: { a: MATCHED }, total: 4 });
    await show(fake.port);
    let refuse = () => undefined as void;
    fake.calls.workDetails.mockImplementationOnce(() => new Promise((_, reject) => { refuse = () => reject({ code: "storage_failed" }); }));
    fake.look({ folderId: "b", attempt: 1, stage: "metadata" } as never);
    await waitFor(() => expect(fake.calls.workDetails).toHaveBeenCalledTimes(2));
    fake.look({ folderId: "c", attempt: 1, stage: "metadata" } as never);
    await waitFor(() => expect(rowOf("c")).toHaveTextContent("作品 c"));
    expect(fake.calls.workDetails.mock.calls.slice(1).map(([input]) => input.folderIds)).toEqual([["b"], ["c"]]);
    expect(rowOf("b")).toHaveTextContent("正在读取");
    await act(async () => { refuse(); });
    expect(rowOf("b")).toHaveTextContent("未命名作品");
  });

  it("sct_8_a_work_that_the_database_does_not_know_is_unnamed_not_being_read", async () => {
    const fake = makePort({ results: { a: MATCHED } });
    fake.calls.workDetails.mockResolvedValue([]);
    await show(fake.port);
    expect(rowOf("a")).toHaveTextContent("未命名作品");
    expect(rowOf("a")).not.toHaveTextContent("正在读取");
  });

  it("sct_3a_leave_out_and_restore", async () => {
    const fake = makePort({ results: MIXED });
    const view = await show(fake.port);
    expect(writeButton()).toHaveTextContent("写入云盘（2）");
    press("a", "不写入");
    expect(rowOf("a")).toHaveTextContent("不写入");
    expect(rowOf("a")).toHaveFocus();
    expect(writeButton()).toHaveTextContent("写入云盘（1）");
    view.unmount();
    await show(fake.port);
    expect(writeButton()).toHaveTextContent("写入云盘（1）");
    press("a", "恢复");
    expect(rowOf("a")).toHaveFocus();
    expect(writeButton()).toHaveTextContent("写入云盘（2）");
  });

  it("sct_3a_choose_a_hit", async () => {
    const fake = makePort({ results: MIXED });
    fake.calls.scrapeChoose.mockImplementation(() => new Promise(() => undefined));
    await show(fake.port);
    expect(rowOf("b")).toHaveTextContent("2 部作品，请选择");
    press("b", "选择作品");
    fireEvent.click(await screen.findByRole("radio", { name: "示例版本二" }));
    fireEvent.click(screen.getByRole("button", { name: "用这部" }));
    expect(rowOf("b")).toHaveTextContent("匹配");
    expect(rowOf("b")).toHaveFocus();
    expect(fake.calls.scrapeChoose).toHaveBeenCalledWith(expect.objectContaining({ folderId: "b", candidateId: "two" }));
  });

  it("sct_3c_empty_and_reading", async () => {
    const go = vi.fn();
    await show(makePort({ job: false }).port, { onGoToLibrary: go });
    expect(screen.getByText("没有正在刮削的作品")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "去影库" }));
    expect(go).toHaveBeenCalledTimes(1);
    cleanup();
    const fake = makePort({ results: {}, total: 3 });
    fake.calls.scrapeResults.mockImplementation(() => new Promise(() => undefined));
    await show(fake.port);
    await waitFor(() => expect(screen.getAllByText("正在读取").length).toBeGreaterThan(0));
    expect(screen.queryByText("没有正在刮削的作品")).not.toBeInTheDocument();
    cleanup();
    render(<ScrapePage onGoToLibrary={go} />);
    expect(screen.getByText("没有正在刮削的作品")).toBeInTheDocument();
  });

  it("sct_4_button_writes_all_or_the_selection", async () => {
    const fake = makePort({ results: { a: MATCHED, b: MATCHED, c: MATCHED } });
    fake.calls.scrapeCommit.mockImplementation(() => new Promise(() => undefined));
    await show(fake.port);
    fireEvent.click(chip("待选"));
    expect(writeButton()).toHaveTextContent("写入云盘（3）");
    fireEvent.click(chip("全部"));
    fireEvent.click(rowOf("c"));
    fireEvent.click(rowOf("a"), { ctrlKey: true });
    expect(writeButton()).toHaveTextContent("写入云盘（2）");
    fireEvent.click(writeButton());
    // UX-01: shown before the core answers.
    expect(rowOf("a")).toHaveTextContent("写入中");
    expect(rowOf("b")).toHaveTextContent("匹配");
    await flush();
    expect(fake.calls.scrapeCommit).toHaveBeenCalledWith(expect.objectContaining({ folderIds: ["a", "c"] }));
  });

  it("sct_4_a_failed_commit_takes_its_optimistic_state_back", async () => {
    const fake = makePort({ results: { a: MATCHED } });
    let refuse: (reason: unknown) => void = () => undefined;
    fake.calls.scrapeCommit.mockImplementation(() => new Promise((_, reject) => { refuse = reject; }));
    await show(fake.port);
    fireEvent.click(writeButton());
    expect(rowOf("a")).toHaveTextContent("写入中");
    await act(async () => { refuse({ code: "source_changed" }); });
    await flush();
    await waitFor(() => expect(rowOf("a")).not.toHaveTextContent("写入中"));
    expect(screen.getByText("操作失败，请重试")).toBeInTheDocument();
  });

  it("sct_4_zero_disables", async () => {
    await show(makePort({ results: MIXED }).port);
    fireEvent.click(rowOf("c"));
    expect(writeButton()).toHaveTextContent("写入云盘（0）");
    expect(writeButton()).toBeDisabled();
  });

  it("sct_lib_b67_lib_b33_stop_asks_nothing_lib_b71_finished_card_discard_one_secondary_button", async () => {
    const user = userEvent.setup();
    const running = makePort({ results: { a: MATCHED, b: null }, total: 2 });
    running.calls.scrapeCommit.mockImplementation(() => new Promise(() => undefined));
    await show(running.port);
    expect(card()).toHaveTextContent("正在查找 1 / 2");
    expect(card()).toHaveTextContent("可以切换页面，查找会继续");
    expect(secondary().map((button) => button.textContent)).toEqual(["停止"]);
    await user.click(secondary()[0]!);
    expect(screen.getByRole("dialog")).toHaveTextContent("停止查找？");
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: "停止" })).toHaveFocus();
    expect(screen.getByRole("dialog")).toHaveTextContent("停止后将丢弃已查到的 1 条结果");
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "取消" }));
    expect(running.calls.scrapeCancel).not.toHaveBeenCalled();
    fireEvent.click(writeButton());
    expect(secondary().map((button) => button.textContent)).toEqual(["停止写入"]);
    cleanup();
    sessionStorage.clear();

    const done = makePort({ results: { a: MATCHED } });
    await show(done.port);
    expect(card()).toHaveTextContent("查找完成 1 / 1");
    expect(card()).not.toHaveTextContent("查找会继续");
    expect(secondary().map((button) => button.textContent)).toEqual(["放弃结果"]);
    await user.click(secondary()[0]!);
    expect(screen.getByRole("dialog")).toHaveTextContent("放弃查找结果？");
    expect(screen.getByRole("dialog")).toHaveTextContent("1 条结果");
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: "放弃结果" })).toHaveFocus();
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "取消" }));
    expect(done.calls.scrapeCancel).not.toHaveBeenCalled();
    expect(rowOf("a")).toBeInTheDocument();
    await user.click(secondary()[0]!);
    await user.keyboard("{Enter}");
    await flush();
    expect(done.calls.scrapeCancel).toHaveBeenCalledTimes(1);
    expect(screen.getByText("没有正在刮削的作品")).toBeInTheDocument();
    cleanup();

    const nothing = makePort({ results: { a: null }, total: 1 });
    await show(nothing.port);
    await user.click(secondary()[0]!);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(nothing.calls.scrapeCancel).toHaveBeenCalledTimes(1);
  });

  it("sct_lib2_3_h0_l01_lc_21_lc_22_lc_14_unfinished_rows_and_actions", async () => {
    const ops: LibraryWriteOp[] = [
      { opId: "o1", folderId: "d", step: "upload", error: "network_failed" },
      { opId: "o2", folderId: "z", step: "commit", error: "cancelled" },
    ];
    const fake = makePort({ results: MIXED, ops });
    await show(fake.port);
    expect(ids().slice(0, 2)).toEqual(["d", "z"]);
    expect(rowOf("z")).toHaveTextContent("作品 z");
    expect(rowOf("d")).toHaveTextContent("网络连接失败");
    expect(within(rowOf("d")).getByRole("button", { name: "重试" })).toBeInTheDocument();
    expect(within(rowOf("d")).getByRole("button", { name: "放弃" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "全部重试" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "全部放弃" })).toBeInTheDocument();
    for (const label of ["可写入", "待选", "未匹配", "已写入"]) {
      fireEvent.click(chip(label));
      expect(screen.getByText("2 部作品写入未完成")).toBeInTheDocument();
    }
    fireEvent.click(chip("全部"));
    press("d", "重试");
    await flush();
    expect(fake.calls.writeRetry).toHaveBeenCalledWith(expect.objectContaining({ opId: "o1" }));
    expect(screen.getByText("1 部作品写入未完成")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "全部重试" })).not.toBeInTheDocument();
    press("z", "放弃");
    await flush();
    expect(fake.calls.writeDiscard).toHaveBeenCalledWith(expect.objectContaining({ opId: "o2" }));
    expect(screen.queryByText(/部作品写入未完成/)).not.toBeInTheDocument();
  });

  it("sct_spc_b04_spc2_8_space_notice", async () => {
    const fake = makePort({ job: false, ops: [{ opId: "o1", folderId: "d", step: "upload", error: "drive_space_full" }] });
    fake.calls.writeRetry.mockRejectedValue(new Error("no"));
    await show(fake.port);
    expect(screen.getByText("云盘空间不足，1 部作品未写入")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "查看空间" })).toBeInTheDocument();
    press("d", "重试");
    await flush();
    expect(screen.queryByText("操作失败，请重试")).not.toBeInTheDocument();
  });

  it("sct_ui77_a_work_that_was_not_found_is_named_and_can_be_asked_again", async () => {
    const fake = makePort({ results: MIXED });
    await show(fake.port);
    const line = screen.getByText("2 部失败或未找到").closest<HTMLElement>(".mp-inline-notice")!;
    expect(within(rowOf("a")).queryByRole("button", { name: "重试" })).not.toBeInTheDocument();
    fireEvent.click(within(line).getByRole("button", { name: "全部重试" }));
    expect(rowOf("c")).toHaveTextContent("等待中");
    expect(fake.calls.scrapeRetry).toHaveBeenCalledTimes(1);
    expect(fake.calls.scrapeRetry).toHaveBeenCalledWith(expect.objectContaining({ folderIds: ["c", "d"] }));
  });

  it("sct_ui77_retry_all_from_two_failures_and_running_without_selectable_rows", async () => {
    await show(makePort({ results: { a: FAILED, b: FAILED } }).port);
    expect(screen.getByText("2 部失败")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "全选" }));
    expect(rows().every((row) => row.getAttribute("aria-selected") === "true")).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "取消全选" }));
    expect(rows().every((row) => row.getAttribute("aria-selected") === "false")).toBe(true);
    cleanup();
    await show(makePort({ results: { a: null, b: null }, total: 2 }).port);
    expect(screen.queryByRole("button", { name: "全选" })).not.toBeInTheDocument();
    expect(card()).toHaveTextContent("正在查找 0 / 2");
    expect(card()).toHaveTextContent("已匹配 0 部");
    expect(card()).toHaveTextContent("查找会继续");
  });

  it("sct_kbd_2_stop_confirmation_enter_confirms_yes", async () => {
    const user = userEvent.setup();
    const fake = makePort({ results: { a: MATCHED, b: null }, total: 2 });
    await show(fake.port);
    await user.click(secondary()[0]!);
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: "停止" })).toHaveFocus();
    await user.keyboard("{Enter}");
    await flush();
    expect(fake.calls.scrapeCancel).toHaveBeenCalledTimes(1);
  });

  it("sct_lib_b71_finished_lookup_hides_stop_and_hint_after_partial_write", async () => {
    const fake = makePort({ results: { a: MATCHED, b: MATCHED, c: MATCHED, d: NOT_FOUND, e: NOT_FOUND } });
    await show(fake.port);
    fireEvent.click(rowOf("a"));
    fireEvent.click(writeButton());
    await waitFor(() => expect(secondary().map((button) => button.textContent)).toEqual(["放弃结果"]));
    expect(card()).toHaveTextContent("查找完成 5 / 5");
    expect(card()).not.toHaveTextContent("查找会继续");
    fireEvent.click(secondary()[0]!);
    expect(screen.getByRole("dialog")).toHaveTextContent("放弃查找结果？");
  });

  it("sct_3_the_segment_of_the_app_shows_the_page_and_leads_to_the_library", async () => {
    const user = userEvent.setup();
    // Everything else 影库 asks for stays unanswered.
    const libraryPort = new Proxy(makePort({ job: false }).port, {
      get: (port, name: string) => port[name as keyof LibraryPort]
        ?? (name.startsWith("on") ? async () => () => undefined : () => new Promise(() => undefined)),
    });
    renderApp({ transferPort: queuePort(tasksFor("completed")), libraryPort });
    await waitForFiles();
    await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /^传输/ }));
    const segment = () => within(screen.getByRole("group", { name: "传输队列" })).getByRole("button", { name: "刮削" });
    await user.click(await waitFor(segment));
    expect(await screen.findByText("没有正在刮削的作品")).toBeInTheDocument();
    expect(segment()).toHaveFocus();
    fireEvent.click(chip("待选"));
    await user.click(within(screen.getByRole("group", { name: "传输队列" })).getByRole("button", { name: "PC 下载" }));
    await user.click(await waitFor(segment));
    await waitFor(() => expect(chip("待选")).toHaveAttribute("aria-pressed", "true"));
    await user.click(screen.getByRole("button", { name: "去影库" }));
    await waitFor(() => expect(within(screen.getByRole("navigation")).getByRole("button", { name: /^影库/ })).toHaveAttribute("aria-current", "page"));
  });

  it("sct_lib_b33_ui84_h0_l17_a_large_result_list_renders_only_the_visible_rows", async () => {
    const results = Object.fromEntries(Array.from({ length: 2879 }, (_, index) => [`w${index}`, MATCHED]));
    const fake = makePort({ results });
    await show(fake.port);
    expect(card()).toHaveTextContent("2,879");
    expect(rows().length).toBeGreaterThan(0);
    expect(rows().length).toBeLessThan(60);
    expect(screen.getByRole("listbox")).toHaveStyle({ paddingBottom: expect.stringMatching(/px/) });
    // The page scrolls through all of them: nothing is cut off, so nothing says 「还有 N 项」.
    expect(screen.queryByText(/^还有/)).not.toBeInTheDocument();
    const before = new Map(renders);
    fake.look({ folderId: "w1", attempt: 2, outcome: NOT_FOUND });
    const changed = [...renders].filter(([id, count]) => count !== before.get(id)).map(([id]) => id);
    expect(changed).toEqual(["w1"]);
  });
});
