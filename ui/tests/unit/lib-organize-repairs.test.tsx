// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OrganizeModel } from "../../src/features/library/organize/useOrganize";
import { ScrapeProgress } from "../../src/features/library/components/ScrapeProgress";
import type { ScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import { organizeErrorText, organizeRefusalText, organizeRunView } from "../../src/features/library/organize/reasons";
import type { LibraryPort, OrganizePlanPage, OrganizeProgress, OrganizeRow, OrganizeStatus } from "../../src/domain/library";
import { syntheticOrganize } from "../../preview/scenarios/libraryOrganize";
import {
  Host,
  SESSION,
  counts,
  driveFolder,
  driveVideo,
  makeListDirectory,
  makePort,
  openPlan,
  progressEvent,
  runFixture,
  statusFixture,
  text,
  unitEntry,
  videoEntry,
} from "./support/libOrganize";
import { flush, libraryWork, mountLibrary } from "./support/libraryPage";

beforeEach(() => {
  localStorage.clear();
});
afterEach(cleanup);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("library organize review repairs (ORGUI-1..12, LIB-B58..B61)", () => {
  it("lib_b61_orgui_1_stopped_forward_run_opens_preview_with_replacing_notice_and_undo_stopped_opens_panel", async () => {
    const fake = makePort({ status: statusFixture(runFixture("stopped", "stopped"), { ...counts(5, 2, 2), canUndo: true }) });
    let model!: OrganizeModel;
    render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);
    await waitFor(() => expect(model.canResume).toBe(true));

    // Clicking 整理文件夹… starts a new preview instead of trapping the user on the old stopped run.
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(screen.getByRole("menuitem", { name: "整理文件夹…" }));
    expect(await screen.findByRole("dialog", { name: "选择要整理的文件夹" })).toBeInTheDocument();

    await act(async () => {
      await model.confirmSources([{ id: "root-a", name: "影库示例 A" }, { id: "root-b", name: "影库示例 B" }]);
    });
    const dialog = await screen.findByRole("dialog", { name: "整理文件夹" });
    expect(within(dialog).getByRole("button", { name: "开始整理 3 个文件夹" })).toBeEnabled();
    expect(within(dialog).getByText("上次整理还没做完，开始新的整理后不能再继续上次的")).toBeInTheDocument();

    cleanup();
    // An unfinished undo still blocks planning and opens the run panel directly.
    const undoFake = makePort({ status: statusFixture(runFixture("undoing", "stopped"), { ...counts(5, 2, 0), canUndo: true }) });
    let undoModel!: OrganizeModel;
    render(<Host fake={undoFake} listDirectory={makeListDirectory()} expose={(m) => { undoModel = m; }} />);
    await waitFor(() => expect(undoModel.canContinueUndo).toBe(true));
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(screen.getByRole("menuitem", { name: "整理文件夹…" }));
    const undoDialog = await screen.findByRole("dialog", { name: "整理文件夹" });
    expect(within(undoDialog).getByRole("button", { name: "继续撤销" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "选择要整理的文件夹" })).toBeNull();
  });

  it("orgui_2_picked_source_folder_is_selectable_as_destination", async () => {
    const fake = makePort();
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    const changeButtons = within(dialog).getAllByRole("button", { name: "更改" });
    fireEvent.click(changeButtons[1]!);

    const picker = await screen.findByRole("dialog", { name: "选择目标文件夹" });
    const rootB = await within(picker).findByRole("option", { name: "影库示例 B" });
    expect(rootB).not.toHaveAttribute("aria-disabled", "true");
    fireEvent.click(rootB);
    const confirm = within(picker).getByRole("button", { name: "放到此处" });
    expect(confirm).toBeEnabled();
    fireEvent.click(confirm);

    await waitFor(() => expect(fake.port.organizePlan).toHaveBeenCalledWith(expect.objectContaining({ destinationId: "root-b" })));
  });

  it("lib_b58_orgui_3_stale_status_cannot_regress_done_and_finish_run_ignores_superseded_attempt", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });

    const staleStatus = deferred<OrganizeStatus>();
    const doneStatus = deferred<OrganizeStatus>();
    vi.mocked(fake.port.organizeStatus)
      .mockImplementationOnce(() => staleStatus.promise)
      .mockImplementationOnce(() => doneStatus.promise);

    // Trigger status read #1 while running (popover open).
    act(() => { getModel().setPopoverOpen(true); });
    // Run finishes with seq 2 and triggers finishRun's status read #2.
    fake.emit(progressEvent("done", 3, 3, { seq: 2 }));
    await act(async () => {
      doneStatus.resolve(statusFixture(runFixture("done"), { seq: 2, ...counts(3, 3, 3), canUndo: true }));
    });
    expect(await screen.findByText("已整理 3 个番号")).toBeInTheDocument();

    // Late status #1 (seq 1 < seen seq 2) must be dropped.
    await act(async () => {
      staleStatus.resolve(statusFixture(runFixture("running"), { seq: 1, ...counts(3, 1, 1) }));
    });
    expect(getModel().run?.status).toBe("done");
    expect(screen.queryByRole("button", { name: "正在整理" })).toBeNull();

    // Now test ORGUI-3(c): undo starts before finishRun's status resolves -> old done card must not appear.
    cleanup();
    const fake2 = makePort();
    const getModel2 = await openPlan(fake2);
    await act(async () => { await getModel2().start(); });
    const delayedFinish = deferred<OrganizeStatus>();
    vi.mocked(fake2.port.organizeStatus)
      .mockImplementationOnce(() => delayedFinish.promise)
      .mockResolvedValue(statusFixture(runFixture("undoing"), { seq: 3, ...counts(3, 0, 0), canUndo: false }));

    fake2.emit(progressEvent("done", 3, 3, { seq: 2 }));
    // Start undo immediately before delayedFinish resolves.
    await act(async () => { await getModel2().undoRun(); });
    expect(screen.getByRole("button", { name: "正在撤销" })).toBeInTheDocument();
    await act(async () => {
      delayedFinish.resolve(statusFixture(runFixture("done"), { seq: 2, ...counts(3, 3, 3), canUndo: true }));
    });
    expect(getModel2().result).toBeNull();
    expect(document.querySelector(".mp-batch-result")).toBeNull();
  });

  it("lib_b58_orgui_3_subscribes_before_initial_status_and_drops_older_initial_snapshot", async () => {
    const fake = makePort();
    const subReady = deferred<() => void>();
    const initialStatus = deferred<OrganizeStatus>();
    let handler!: (event: OrganizeProgress) => void;
    vi.mocked(fake.port.onOrganizeProgress).mockImplementationOnce((fn) => {
      handler = fn;
      return subReady.promise;
    });
    vi.mocked(fake.port.organizeStatus).mockImplementationOnce(() => initialStatus.promise);

    let model!: OrganizeModel;
    render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);
    await act(async () => undefined);
    // LIB-B58: organizeStatus must not fire before onOrganizeProgress has subscribed.
    expect(fake.port.organizeStatus).not.toHaveBeenCalled();

    await act(async () => { subReady.resolve(() => undefined); });
    await waitFor(() => expect(fake.port.organizeStatus).toHaveBeenCalledTimes(1));

    // A live done event arrives (seq 5) before initialStatus (seq 4) resolves.
    act(() => { handler(progressEvent("done", 3, 3, { seq: 5 })); });
    await act(async () => {
      initialStatus.resolve(statusFixture(runFixture("running"), { seq: 4, ...counts(3, 1, 1) }));
    });
    expect(model.progress?.status).toBe("done");
    expect(model.progress?.seq).toBe(5);
  });

  it("lib_b58_orgui_4_late_event_from_stopped_attempt_is_dropped_and_idempotent_commands_reconcile", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });
    fake.setStatus(runFixture("stopped", "stopped"), { seq: 51, ...counts(3, 1, 1), canUndo: true });
    fake.emit(progressEvent("stopped", 1, 3, { seq: 51, errorCode: "stopped" }));
    await waitFor(() => expect(getModel().canResume).toBe(true));

    const resumeGate = deferred<{ runId: string }>();
    vi.mocked(fake.port.organizeResume).mockImplementationOnce(() => resumeGate.promise);
    act(() => { void getModel().resume(); });

    // Late seq 51 stopped event arrives while resume is in flight; new attempt emits seq 52 & 53.
    fake.emit(progressEvent("stopped", 1, 3, { seq: 51, errorCode: "stopped" }));
    fake.emit(progressEvent("running", 2, 3, { seq: 52 }));
    fake.setStatus(runFixture("done"), { seq: 53, ...counts(3, 3, 3), canUndo: true });
    fake.emit(progressEvent("done", 3, 3, { seq: 53 }));
    await act(async () => { resumeGate.resolve({ runId: "run-1" }); });
    await waitFor(() => expect(getModel().run?.status).toBe("done"));
    expect(await screen.findByText("已整理 3 个番号")).toBeInTheDocument();

    // Idempotent undo on already-undone run (no events emitted) reconciles out of 正在撤销.
    cleanup();
    const undoneFake = makePort({ status: statusFixture(runFixture("done"), { seq: 10, ...counts(2, 2, 2), canUndo: true }) });
    vi.mocked(undoneFake.port.organizeUndo).mockImplementationOnce(async () => {
      undoneFake.setStatus(runFixture("undone"), { seq: 10, ...counts(2, 2, 0), canUndo: false });
      return { runId: "run-1" };
    });
    let undoneModel!: OrganizeModel;
    render(<Host fake={undoneFake} listDirectory={makeListDirectory()} expose={(m) => { undoneModel = m; }} />);
    await waitFor(() => expect(undoneModel.canUndo).toBe(true));
    await act(async () => { await undoneModel.undoRun(); });
    await waitFor(() => expect(undoneModel.run?.status).toBe("undone"));
    expect(screen.queryByRole("button", { name: "正在撤销" })).toBeNull();
  });

  it("lib_b59_orgui_5_inactive_undo_with_rate_limited_or_gave_up_reads_as_stopped", async () => {
    const fake = makePort({
      status: statusFixture(runFixture("undoing", "rate_limited", { resumeAt: null }), { ...counts(5, 2, 0), canUndo: true }),
    });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    const button = await screen.findByRole("button", { name: "撤销已停止" });
    fireEvent.click(button);
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    expect(within(popover).getByRole("button", { name: "继续撤销" })).toBeInTheDocument();
    expect(within(popover).queryByRole("button", { name: "停止" })).toBeNull();
    fireEvent.click(screen.getByTestId("menu-anchor"));
    expect(screen.getByRole("menuitem", { name: "继续撤销" })).toBeInTheDocument();

    cleanup();
    expect(organizeRunView(runFixture("undoing", "rate_limit_gave_up"))).toBe("undoStopped");
    const gaveUpFake = makePort({
      status: statusFixture(runFixture("undoing", "rate_limit_gave_up", { resumeAt: null }), { ...counts(5, 2, 0), canUndo: true }),
    });
    render(<Host fake={gaveUpFake} listDirectory={makeListDirectory()} />);
    fireEvent.click(await screen.findByRole("button", { name: "撤销已停止" }));
    const gaveUpPopover = await screen.findByRole("dialog", { name: "整理进度" });
    expect(gaveUpPopover).toHaveTextContent("服务器一直要求放慢速度，请稍后继续");
    expect(within(gaveUpPopover).getByRole("button", { name: "继续撤销" })).toBeInTheDocument();
  });

  it("lib_b60_orgui_6_start_stays_disabled_until_all_plan_pages_finish_and_stale_sources_cannot_clobber", async () => {
    const rows: OrganizeRow[] = Array.from({ length: 450 }, (_, index) => ({
      rowId: `demo|N-${index}`, key: { family: "demo", number: `N-${index}` }, decision: "pair", ticked: true,
      unitId: `u-${index}`, targetFolderName: `N-${index}.示例`,
      entries: [videoEntry(`v-${index}`, `N-${index}.wmv`), unitEntry(`u-${index}`, `N-${index}.示例`)],
    }));
    const page2 = deferred<OrganizePlanPage>();
    const fake = makePort({ rows, pageSize: 200 });
    vi.mocked(fake.port.organizePlanPage)
      .mockImplementationOnce(() => page2.promise)
      .mockImplementationOnce(async () => ({ rows: rows.slice(400, 450), nextCursor: null }));

    let model!: OrganizeModel;
    render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);
    act(() => { void model.confirmSources([{ id: "root-a", name: "影库示例 A" }]); });

    const dialog = await screen.findByRole("dialog", { name: "整理文件夹" });
    await waitFor(() => expect(model.planState).toBe("ready"));
    const startButton = within(dialog).getByRole("button", { name: "开始整理 200 个文件夹" });
    expect(startButton).toBeDisabled();
    fireEvent.keyDown(dialog, { key: "Enter" });
    expect(fake.port.organizeStart).not.toHaveBeenCalled();

    await act(async () => { page2.resolve({ rows: rows.slice(200, 400), nextCursor: "400" }); });
    const fullStart = await within(dialog).findByRole("button", { name: "开始整理 450 个文件夹" });
    await waitFor(() => expect(fullStart).toBeEnabled());
    fireEvent.click(fullStart);
    await waitFor(() => expect(fake.port.organizeStart).toHaveBeenCalledWith(expect.objectContaining({
      selectedRowIds: expect.arrayContaining(["demo|N-0", "demo|N-449"]),
    })));
    expect(vi.mocked(fake.port.organizeStart).mock.calls[0]![0].selectedRowIds).toHaveLength(450);

    // Stale confirmSources must respect newer allTogether and must not overwrite a newer destination.
    cleanup();
    const listGate = deferred<{ items: ReturnType<typeof driveVideo>[]; nextCursor: null }>();
    const listDirectory = vi.fn(async ({ parentId }: { parentId: string | null }) => (
      parentId === "root-a" ? listGate.promise : { items: [driveFolder("root-a", "A"), driveFolder("root-b", "B")], nextCursor: null }
    ));
    const fake2 = makePort();
    let model2!: OrganizeModel;
    render(<Host fake={fake2} listDirectory={listDirectory as unknown as ReturnType<typeof makeListDirectory>} expose={(m) => { model2 = m; }} />);
    act(() => { void model2.confirmSources([{ id: "root-a", name: "A" }, { id: "root-b", name: "B" }]); });
    act(() => { model2.changeAllTogether(false); });
    act(() => { model2.confirmDestination({ id: "root-b", name: "B" }); });
    await waitFor(() => expect(fake2.port.organizePlan).toHaveBeenCalledWith(expect.objectContaining({ destinationId: "root-b", allTogether: false })));
    await act(async () => { listGate.resolve({ items: [driveVideo("v", "a.wmv")], nextCursor: null }); });
    expect(model2.destination?.id).toBe("root-b");
    expect(fake2.port.organizePlan).toHaveBeenCalledTimes(1);
  });

  it("orgui_7_library_page_wires_popover_open_status_reads_and_keeps_button_enabled_when_scrape_busy", async () => {
    const handlers = new Set<(event: OrganizeProgress) => void>();
    let status = statusFixture(runFixture("running"), { seq: 1, ...counts(10, 2, 2), currentName: "DEMO-001" });
    const organizeStatus = vi.fn(async () => status);
    mountLibrary([libraryWork("w1")], {
      organizeStatus,
      onOrganizeProgress: vi.fn(async (handler) => {
        handlers.add(handler);
        return () => handlers.delete(handler);
      }),
    });
    await flush();
    const beforeOpen = organizeStatus.mock.calls.length;
    const button = await screen.findByRole("button", { name: "正在整理" });
    fireEvent.click(button);
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    await waitFor(() => expect(organizeStatus.mock.calls.length).toBeGreaterThan(beforeOpen));
    expect(popover).toHaveTextContent("正在移动 DEMO-001");

    const nowSpy = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 2_000);
    try {
      status = statusFixture(runFixture("running"), { seq: 2, ...counts(10, 3, 3), currentName: "DEMO-002" });
      act(() => { for (const fn of handlers) fn({ ...progressEvent("running", 3, 10, { seq: 2 }), sessionId: "s" }); });
      await waitFor(() => expect(popover).toHaveTextContent("正在移动 DEMO-002"));
    } finally {
      nowSpy.mockRestore();
    }

    // Scrape busy must not disable the header button while an organize run is visible.
    cleanup();
    const busyJob = { busy: true, ops: [], progressVisible: false, progressLabel: "", progressFailed: false, progressRows: [], progressError: "", lookup: { visible: false, running: false, dropCount: 0, done: 0, total: 0, matched: 0 } } as unknown as ScrapeJob;
    render(<ScrapeProgress job={busyJob} disabled={false} organize={{ visible: true, label: "正在整理", failed: false, panelLabel: "整理进度", section: null }} />);
    expect(screen.getByRole("button", { name: "正在整理" })).toBeEnabled();
  });

  it("orgui_8_identical_count_events_cause_no_extra_renders_and_groups_stay_memoized", async () => {
    const rows: OrganizeRow[] = Array.from({ length: 1600 }, (_, index) => ({
      rowId: `demo|N-${index}`, key: { family: "demo", number: `N-${index}` }, decision: "pair", ticked: true,
      unitId: `u-${index}`, targetFolderName: `N-${index}.示例`,
      entries: [videoEntry(`v-${index}`, `N-${index}.wmv`), unitEntry(`u-${index}`, `N-${index}.示例`)],
    }));
    const fake = makePort({ rows, pageSize: 200 });
    let renders = 0;
    const getModel = await openPlan(fake, makeListDirectory(), 1600, () => { renders += 1; });
    const memoGroups = getModel().groups;
    await act(async () => { await getModel().start(); });
    expect(getModel().groups).toBe(memoGroups);

    const before = renders;
    for (let seq = 1; seq <= 800; seq += 1) {
      fake.emit(progressEvent("running", 1, 1600, { seq, moved: 1 }));
    }
    expect(renders - before).toBeLessThanOrEqual(2);
  });

  it("orgui_9_refused_undo_and_resume_restore_state_show_panel_error_and_in_flight_stop_fires_after_start", async () => {
    // 1. Refused undo from stopped undo at 5/10 keeps 5/10 and shows error inside OrganizeRunPanel.
    const fake = makePort({
      status: statusFixture(runFixture("undoing", "stopped"), { ...counts(10, 5, 0), canUndo: true }),
    });
    vi.mocked(fake.port.organizeUndo).mockRejectedValueOnce({ code: "ipc_failed", messageKey: "ipc.failed", retry: "manual" });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(await screen.findByRole("button", { name: "撤销已停止" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    fireEvent.click(within(popover).getByRole("button", { name: "继续撤销" }));
    await waitFor(() => expect(popover).toHaveTextContent("整理请求未完成，请重试"));
    expect(popover).toHaveTextContent("撤销已停止 5 / 10");

    // 2. Refused resume from result card restores the result card.
    cleanup();
    const fake2 = makePort();
    const getModel2 = await openPlan(fake2);
    fake2.setStatus(runFixture("stopped", "failed"), {
      ...counts(3, 3, 2, 1),
      canUndo: true,
      issues: [{ groupKey: "demo|DEMO-003", name: "DEMO-003", outcome: "failed", reason: "failed" }],
      issuesTotal: 1,
    });
    await act(async () => { await getModel2().start(); });
    fake2.emit(progressEvent("stopped", 3, 3, { seq: 2, moved: 2, failed: 1, errorCode: "failed" }));
    const card = (await screen.findByText("已整理 2 个番号，1 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    vi.mocked(fake2.port.organizeResume).mockRejectedValueOnce({ code: "ipc_failed", messageKey: "ipc.failed", retry: "manual" });
    fireEvent.click(within(card).getByRole("button", { name: "重试" }));
    expect(await screen.findByText("已整理 2 个番号，1 个没有完成")).toBeInTheDocument();

    // 3. Stop clicked while start is in flight sends organizeStop once start resolves.
    cleanup();
    const startGate = deferred<{ runId: string }>();
    const fake3 = makePort({ start: vi.fn(() => startGate.promise) as unknown as LibraryPort["organizeStart"] });
    const getModel3 = await openPlan(fake3);
    act(() => { void getModel3().start(); });
    act(() => { void getModel3().stop(); });
    expect(fake3.port.organizeStop).not.toHaveBeenCalled();
    await act(async () => { startGate.resolve({ runId: "run-9" }); });
    await waitFor(() => expect(fake3.port.organizeStop).toHaveBeenCalledWith({ expectedSessionId: SESSION, runId: "run-9" }));
  });

  it("orgui_10_undo_heading_uses_wire_total_retry_shows_without_issues_and_all_codes_map_to_copy", async () => {
    // 1. Undo with 200 listed / 350 wire total shows 350 in heading and 还有 150 个.
    const fake = makePort({ status: statusFixture(runFixture("done"), { ...counts(10, 10, 10), canUndo: true }) });
    const left = Array.from({ length: 200 }, (_, i) => ({ entryId: `e-${i}`, name: `file-${i}.wmv`, reason: "moved_again" }));
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "撤销上次整理" }));
    await waitFor(() => expect(fake.port.organizeUndo).toHaveBeenCalled());
    fake.setStatus(runFixture("undone"), {
      seq: 2,
      ...counts(10, 8, 0, 2),
      undo: { restored: 8, trashedFolders: 0, left, leftTotal: 350 },
    });
    fake.emit(progressEvent("undone", 8, 10, { seq: 2, moved: 0, failed: 2 }));
    const undoCard = (await screen.findByText("350 项未撤销")).closest<HTMLElement>(".mp-batch-result")!;
    expect(undoCard).toHaveTextContent("还有 150 个");

    // 2. When readStatus fails after stopped+failed, 重试 still renders.
    cleanup();
    const fake2 = makePort();
    const getModel2 = await openPlan(fake2);
    await act(async () => { await getModel2().start(); });
    vi.mocked(fake2.port.organizeStatus).mockRejectedValue(new Error("read"));
    fake2.emit(progressEvent("stopped", 5, 5, { seq: 2, moved: 3, failed: 2, errorCode: "failed" }));
    const card = (await screen.findByText("已整理 3 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(within(card).getByRole("button", { name: "重试" })).toBeInTheDocument();

    // 3. Every newly ruled core error code maps to exact Chinese copy without fallback.
    const expected: Record<string, string> = {
      rate_limit_gave_up: "服务器一直要求放慢速度，请稍后继续",
      drive_not_found: "文件夹已不存在",
      cancelled: "已取消",
      stale_session: "账号已切换",
      operation_not_found: "没有可以继续的整理",
    };
    for (const [code, label] of Object.entries(expected)) {
      expect(organizeErrorText(code)).toBe(label);
      expect(organizeErrorText(code)).not.toBe(text.fallbackReason);
    }
    expect(organizeRefusalText({ code: "operation_not_found" }, "fallback")).toBe("没有可以继续的整理");
    expect(organizeRefusalText({ code: "stale_session" }, "fallback")).toBe("账号已切换");
  });

  it("orgui_11_preview_matches_core_refusals_can_undo_empty_undo_and_monotonic_seq", async () => {
    vi.useFakeTimers();
    try {
      const service = syntheticOrganize((sessionId) => sessionId, { organizeStepDelayMs: 50 });
      const events: OrganizeProgress[] = [];
      const off = await service.onOrganizeProgress((event) => events.push(event));
      const plan = await service.organizePlan({ expectedSessionId: SESSION, folderIds: ["a"], destinationId: "a", allTogether: true });
      await service.organizeStart({ expectedSessionId: SESSION, planId: plan.planId, selectedRowIds: ["demo|DEMO-001", "demo|DEMO-002"] });
      await vi.runAllTimersAsync();
      const doneSeq = (await service.organizeStatus({ expectedSessionId: SESSION })).seq;
      expect(doneSeq).toBeGreaterThan(0);

      // Start undo, stop immediately -> canUndo stays true, starting a new run rejects with undo_unfinished.
      await service.organizeUndo({ expectedSessionId: SESSION });
      await service.organizeStop({ expectedSessionId: SESSION });
      const stoppedUndo = await service.organizeStatus({ expectedSessionId: SESSION });
      expect(stoppedUndo.canUndo).toBe(true);
      expect(stoppedUndo.seq).toBeGreaterThan(doneSeq);

      const plan2 = await service.organizePlan({ expectedSessionId: SESSION, folderIds: ["a"], destinationId: "a", allTogether: true });
      await expect(service.organizeStart({ expectedSessionId: SESSION, planId: plan2.planId })).rejects.toMatchObject({ code: "undo_unfinished" });

      // Continue undo -> seq keeps growing strictly without resetting.
      await service.organizeUndo({ expectedSessionId: SESSION });
      await vi.runAllTimersAsync();
      for (let i = 1; i < events.length; i += 1) {
        expect(events[i]!.seq).toBeGreaterThan(events[i - 1]!.seq);
      }
      off();

      // Undo of a run where nothing moved ends as undone instead of throwing operation_not_found.
      const failService = syntheticOrganize((sessionId) => sessionId, { organizeStepDelayMs: 1, organizeMode: "failed" });
      const failPlan = await failService.organizePlan({ expectedSessionId: SESSION, folderIds: ["a"], destinationId: "a", allTogether: true });
      await failService.organizeStart({ expectedSessionId: SESSION, planId: failPlan.planId, selectedRowIds: ["demo|DEMO-001"] });
      await vi.runAllTimersAsync();
      await expect(failService.organizeUndo({ expectedSessionId: SESSION })).resolves.toHaveProperty("runId");
      await vi.runAllTimersAsync();
      expect((await failService.organizeStatus({ expectedSessionId: SESSION })).run?.status).toBe("undone");
    } finally {
      vi.useRealTimers();
    }
  });

  it("orgui_12_destination_picker_restores_focus_and_panel_offers_view_result_after_restart", async () => {
    const fake = makePort();
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    const changeDest = within(dialog).getAllByRole("button", { name: "更改" })[1]!;
    changeDest.getBoundingClientRect = () => ({
      left: 10, top: 10, right: 60, bottom: 40, width: 50, height: 30, x: 10, y: 10, toJSON: () => ({}),
    } as DOMRect);
    changeDest.focus();
    fireEvent.click(changeDest);

    const picker = await screen.findByRole("dialog", { name: "选择目标文件夹" });
    fireEvent.keyDown(picker, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "选择目标文件夹" })).toBeNull());
    expect(document.activeElement).toBe(changeDest);

    fireEvent.keyDown(dialog, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "整理文件夹" })).toBeNull());

    // After restart with stopped+failed, card does not auto-open; panel offers 查看结果 only while card is closed.
    cleanup();
    const restartFake = makePort({
      status: statusFixture(runFixture("stopped", "failed"), {
        seq: 5,
        ...counts(10, 10, 8, 2),
        canUndo: true,
        issues: [{ groupKey: "demo|DEMO-009", name: "DEMO-009", outcome: "failed", reason: "failed" }],
        issuesTotal: 2,
      }),
    });
    render(<Host fake={restartFake} listDirectory={makeListDirectory()} />);
    const button = await screen.findByRole("button", { name: "整理未全部完成" });
    expect(document.querySelector(".mp-batch-result")).toBeNull();
    fireEvent.click(button);
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    const viewResult = within(popover).getByRole("button", { name: "查看结果" });
    fireEvent.click(viewResult);

    const card = (await screen.findByText("已整理 8 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card).toHaveTextContent("DEMO-009整理失败");
    expect(within(popover).queryByRole("button", { name: "查看结果" })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "关闭" }));
    await waitFor(() => expect(document.querySelector(".mp-batch-result")).toBeNull());
    expect(within(popover).getByRole("button", { name: "查看结果" })).toBeInTheDocument();
  });
});
