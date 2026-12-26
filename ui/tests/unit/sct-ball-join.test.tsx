import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { createScrapeJobStore, ScrapeJobContext, ScrapeJobHost } from "../../src/features/library/scrapeJob";
import type { LibraryPort } from "../../src/domain/library";
import { libraryWork } from "./support/libraryPage";
import { scrapeBallSection } from "../../src/app/hooks/scrapeBallSection";
import { ScrapeBall } from "../../src/app/ScrapeBall";
import { ScrapeAppShell } from "../../src/app/ScrapeAppShell";
import { transferActiveCount } from "../../src/domain/queues";
import { useScrapeBall } from "../../src/app/hooks/useScrapeBall";

const store = () => createScrapeJobStore();
const actions = (value: ReturnType<typeof store>) => ({ ...value.actions, stopPreview: vi.fn(async () => true), stopWriting: vi.fn() });
const visible = (value: ReturnType<typeof store>) => ({ ...value.getState(), lookup: { ...value.getState().lookup, visible: true, running: true, total: 2, done: 1, matched: 1, dropCount: 1 } });

it("sct_6_mapping_phases_and_counts", () => {
  const s = store();
  const running = visible(s);
  expect(scrapeBallSection(s.getState())).toBeUndefined();
  expect(scrapeBallSection({ ...running, loadingList: true })?.phase).toBe("reading");
  expect(scrapeBallSection(running)).toMatchObject({ phase: "looking", action: "stop", activeCount: 1 });
  expect(scrapeBallSection({ ...running, lookup: { ...running.lookup, running: false } })).toMatchObject({ phase: "waiting", action: "discard", activeCount: 0 });
  expect(scrapeBallSection({ ...running, writeProgress: { running: true, total: 2, done: 1 } })).toMatchObject({ phase: "writing", action: "stop_writing", activeCount: 2 });
});

it("sct_6_list_shows_running_then_newest_results_before_waiting_works", () => {
  const state = visible(store());
  const row = (n: number, extra: object) => ({ work: libraryWork(`w${n}`), attempt: 1, checked: false, ...extra });
  const found = { outcome: { kind: "not_found" as const } };
  const rows = Array.from({ length: 200 }, (_, n) => row(n, n < 60 ? found : n === 60 ? { stage: "metadata" as const } : {}));
  const recent = scrapeBallSection({ ...state, rows })!.recent;
  expect(recent).toHaveLength(50);
  expect(recent.slice(0, 3)).toMatchObject([{ folderId: "w60", state: "running" }, { folderId: "w59", state: "not_found" }, { folderId: "w58" }]);
  expect(scrapeBallSection({ ...state, rows: rows.slice(58, 64) })!.recent.map((item) => item.folderId)).toEqual(["w60", "w59", "w58", "w61", "w62", "w63"]);
  expect(scrapeBallSection({ ...state, rows: [row(1, { ...found, refused: "source_changed" })] })!.recent[0]!.state).toBe("failed");
});

it("sct_6_unmatched_is_the_number_of_the_page_and_a_name_that_is_read_is_not_unnamed", () => {
  const state = visible(store());
  const found = (kind: string, n: number) => ({ work: { ...libraryWork(`w${n}`), rootId: "", title: null, code: null, manualCode: null }, attempt: 1, checked: false,
    outcome: (kind === "ambiguous" ? { kind, value: [] } : kind === "failed" ? { kind, value: "timeout" } : { kind }) as never });
  const rows = [found("ambiguous", 1), found("not_found", 2), found("failed", 3)];
  // Six done: three written before, one with versions to choose from, two without a match.
  const section = scrapeBallSection({ ...state, rows, lookup: { ...state.lookup, done: 6, total: 6, matched: 3 } })!;
  expect(section).toMatchObject({ matched: 3, unmatched: 2 });
  // A work with an unfinished write stands there as that write.
  const unfinished = [{ opId: "op", folderId: "w3", step: "upload" as const, error: null }];
  expect(scrapeBallSection({ ...state, rows, unfinished })).toMatchObject({ unmatched: 1 });
  expect(section.recent.map((row) => row.name)).toEqual(["正在读取", "正在读取", "正在读取"]);
  const names = new Map([["w1", rows[0]!.work]]);
  expect(scrapeBallSection({ ...state, rows, names })!.recent.find((row) => row.folderId === "w1")!.name).toBe("未命名作品");
});

it("sct_6b_counts_all_four_queues", () => {
  const section = { activeCount: 2, completedCount: 0, failedCount: 0, recent: [] };
  expect(transferActiveCount({ sessionId: "s", download: section, upload: section, cloud: section }, 1)).toBe(7);
});

it("sct_6b_sidebar_and_ball_show_the_same_mixed_count", () => {
  const s = store();
  s.publish(visible(s), actions(s));
  const section = { activeCount: 2, completedCount: 0, failedCount: 0, recent: [] };
  const summary = { sessionId: "s", download: section, upload: section, cloud: section };
  render(<ScrapeJobContext.Provider value={s}>
    <ScrapeAppShell summary={summary} wallpaperSrc="" brandName="brand" brandLogoSrc="" navAriaLabel="nav" toolbarAriaLabel="toolbar"
      transitionKey="files" navItems={[{ id: "transfers", label: "传输", icon: "download", active: false, onSelect: () => {} }]}>
      <ScrapeBall sessionId="s" summary={summary} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} />
    </ScrapeAppShell>
  </ScrapeJobContext.Provider>);
  expect(screen.getByRole("button", { name: /7 个活动任务/ })).toBeInTheDocument();
  expect(screen.getByText("传输").closest("button")).toHaveTextContent("7");
});

it("sct_6a_ball_stop_cancel_enter_and_session_reset", () => {
  const s = store();
  const a = actions(s);
  s.publish(visible(s), a);
  render(<ScrapeJobContext.Provider value={s}><ScrapeBall sessionId="s" summary={null} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} /></ScrapeJobContext.Provider>);
  const ball = screen.getByRole("button", { name: /1 个活动任务/ });
  fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!);
  fireEvent.click(within(screen.getByRole("region", { name: "传输摘要" })).getByRole("button", { name: "停止" }));
  expect(screen.getByRole("dialog", { name: "停止查找？" })).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(a.stopPreview).not.toHaveBeenCalled();
  fireEvent.pointerLeave(ball.closest(".mp-bubble-anchor")!);
  fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!);
  fireEvent.click(within(screen.getByRole("region", { name: "传输摘要" })).getByRole("button", { name: "停止" }));
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Enter" });
  expect(a.stopPreview).toHaveBeenCalledTimes(1);
  act(() => s.reset());
  fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!);
  expect(screen.queryByRole("tab", { name: "刮削" })).not.toBeInTheDocument();
});

it("sct_6_lib_b33c_shows_fifty_writes_and_hidden_count", () => {
  const s = store();
  const state = visible(s);
  const progressRows = Array.from({ length: 50 }, (_, n) => ({ folderId: `w${n}`, title: `work ${n}`, state: "writing" as const }));
  s.publish({ ...state, writeProgress: { running: true, done: 0, total: 2000 }, progressRows, progressHidden: 1950 }, actions(s));
  render(<ScrapeJobContext.Provider value={s}><ScrapeBall sessionId="s" summary={null} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} /></ScrapeJobContext.Provider>);
  fireEvent.pointerEnter(screen.getByRole("button", { name: /活动任务/ }).closest(".mp-bubble-anchor")!);
  expect(screen.getAllByRole("listitem")).toHaveLength(51);
  expect(screen.getByText("还有 1,950 部")).toBeInTheDocument();
});

it("sct_6a_stop_without_results_and_stop_writing_do_not_ask", () => {
  const s = store();
  const a = actions(s);
  const state = visible(s);
  s.publish({ ...state, lookup: { ...state.lookup, dropCount: 0 } }, a);
  render(<ScrapeJobContext.Provider value={s}><ScrapeBall sessionId="s" summary={null} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} /></ScrapeJobContext.Provider>);
  const anchor = screen.getByRole("button", { name: /活动任务/ }).closest(".mp-bubble-anchor")!;
  fireEvent.pointerEnter(anchor);
  fireEvent.click(screen.getByRole("button", { name: "停止" }));
  expect(a.stopPreview).toHaveBeenCalledOnce();
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  act(() => s.publish({ ...state, writeProgress: { running: true, total: 1, done: 0 } }, a));
  fireEvent.pointerEnter(anchor);
  fireEvent.click(screen.getByRole("button", { name: "停止写入" }));
  expect(a.stopWriting).toHaveBeenCalledOnce();
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

it("sct_6_discard_results_confirms_with_enter", () => {
  const s = store();
  const a = actions(s);
  const state = visible(s);
  s.publish({ ...state, lookup: { ...state.lookup, running: false } }, a);
  render(<ScrapeJobContext.Provider value={s}><ScrapeBall sessionId="s" summary={null} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} /></ScrapeJobContext.Provider>);
  fireEvent.pointerEnter(screen.getByRole("button", { name: /活动任务/ }).closest(".mp-bubble-anchor")!);
  fireEvent.click(screen.getByRole("button", { name: "放弃结果" }));
  expect(screen.getByRole("dialog", { name: "放弃查找结果？" })).toBeInTheDocument();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Enter" });
  expect(a.stopPreview).toHaveBeenCalledOnce();
});

it("sct_perf_ball_ignores_events_outside_its_visible_fields", () => {
  const s = store();
  const a = actions(s);
  const state = visible(s);
  let appRenders = 0;
  let ballRenders = 0;
  function Ball() { useScrapeBall(); ballRenders += 1; return null; }
  function App() { appRenders += 1; return <Ball />; }
  s.publish(state, a);
  render(<ScrapeJobContext.Provider value={s}><App /></ScrapeJobContext.Provider>);
  const before = ballRenders;
  act(() => s.publish({ ...state, error: "changed", rows: Array.from({ length: 2879 }, (_, n) => ({ work: { folderId: `w${n}` } })) as typeof state.rows }, a));
  expect(ballRenders - before).toBeLessThanOrEqual(1);
  expect(appRenders).toBe(1);
});

it.each([[false, 1], [true, 0]])("sct_6_a_refused_stop_of_the_ball_is_told_once (page 刮削 shown: %s)", async (pageShown, told) => {
  const s = store();
  const onError = vi.fn();
  const port = {
    onScrapeProgress: async () => () => undefined,
    onWriteProgress: async () => () => undefined,
    writeOpsList: async () => [],
    scrapePreview: async () => ({ jobId: "job" }),
    scrapeCancel: async () => { throw new Error("failed"); },
  } as unknown as LibraryPort;
  render(<ScrapeJobContext.Provider value={s}>
    <ScrapeJobHost store={s} libraryPort={port} sessionId="s" accountKey="a" />
    <ScrapeBall sessionId="s" summary={null} pageShown={pageShown} onError={onError} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} />
  </ScrapeJobContext.Provider>);
  await act(async () => { await s.actions.startPreview([libraryWork("w", { state: "unscraped" })]); });
  fireEvent.pointerEnter(screen.getByRole("button", { name: /活动任务/ }).closest(".mp-bubble-anchor")!);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "停止" })); });
  expect(s.getState().lookup.visible).toBe(true);
  expect(s.getState().error).not.toBe("");
  expect(onError.mock.calls).toEqual(Array.from({ length: told }, () => [s.getState().error]));
});

it("sct_6_the_question_names_the_present_number_and_ends_with_its_job", () => {
  const s = store();
  const a = actions(s);
  const state = { ...visible(s), jobId: "one" };
  const waiting = (dropCount: number, jobId = "one") => act(() => s.publish({ ...state, jobId, lookup: { ...state.lookup, dropCount } }, a));
  waiting(1);
  render(<ScrapeJobContext.Provider value={s}><ScrapeBall sessionId="s" summary={null} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} /></ScrapeJobContext.Provider>);
  fireEvent.pointerEnter(screen.getByRole("button", { name: /活动任务/ }).closest(".mp-bubble-anchor")!);
  fireEvent.click(screen.getByRole("button", { name: "停止" }));
  waiting(37);
  expect(screen.getByRole("dialog", { name: "停止查找？" })).toHaveTextContent("37");
  waiting(2, "two");
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(a.stopPreview).not.toHaveBeenCalled();
});

it("sct_8_after_a_reload_the_ball_asks_for_the_results_once", () => {
  const s = store();
  const a = { ...actions(s), loadResults: vi.fn(async () => undefined) };
  const state = visible(s);
  const rows = (count: number) => Array.from({ length: count }, (_, n) => ({ work: libraryWork(`w${n}`), attempt: 1, checked: false }));
  // A look-up that began in this window has a row for every work.
  s.publish({ ...state, ready: true, rows: rows(2) }, a);
  const view = render(<ScrapeJobContext.Provider value={s}><ScrapeBall sessionId="s" summary={null} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} /></ScrapeJobContext.Provider>);
  expect(a.loadResults).not.toHaveBeenCalled();
  view.unmount();
  s.publish({ ...state, ready: true, rows: [] }, a);
  render(<ScrapeJobContext.Provider value={s}><ScrapeBall sessionId="s" summary={null} onOpenCreate={() => {}} onOpenFull={() => {}} onOpenFailed={() => {}} /></ScrapeJobContext.Provider>);
  act(() => s.publish({ ...state, ready: true, rows: rows(1) }, a));
  expect(a.loadResults).toHaveBeenCalledOnce();
});
