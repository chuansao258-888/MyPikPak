// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OrganizeModel } from "../../src/features/library/organize/useOrganize";
import { organizeErrorText, organizeRefusalText } from "../../src/features/library/organize/reasons";
import type { OrganizeIssue, OrganizeProgress, OrganizeRow, OrganizeStatus } from "../../src/domain/library";
import {
  Host,
  SESSION,
  counts,
  deferred,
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

beforeEach(() => {
  localStorage.clear();
});
afterEach(cleanup);

const issueA: OrganizeIssue = { groupKey: "demo|DEMO-001", name: "DEMO-001", outcome: "failed", reason: "failed" };
const issueB: OrganizeIssue = { groupKey: "demo|DEMO-002", name: "DEMO-002", outcome: "failed", reason: "name_taken" };

function terminalFixtures(mode: "done" | "undone" | "stopped_failed", seq: number): {
  status: OrganizeStatus;
  event: OrganizeProgress;
  summaryText: string;
  detailText: string;
} {
  if (mode === "done") {
    return {
      status: statusFixture(runFixture("done"), {
        seq,
        ...counts(3, 3, 2, 1),
        canUndo: true,
        issues: [issueA],
        issuesTotal: 1,
      }),
      event: progressEvent("done", 3, 3, { seq, moved: 2, failed: 1 }),
      summaryText: "已整理 2 个番号，1 个没有完成",
      detailText: "DEMO-001整理失败",
    };
  }
  if (mode === "stopped_failed") {
    return {
      status: statusFixture(runFixture("stopped", "failed"), {
        seq,
        ...counts(3, 3, 2, 1),
        canUndo: true,
        issues: [issueB],
        issuesTotal: 1,
      }),
      event: progressEvent("stopped", 3, 3, { seq, moved: 2, failed: 1, errorCode: "failed" }),
      summaryText: "已整理 2 个番号，1 个没有完成",
      detailText: "DEMO-002目标位置已有同名文件夹",
    };
  }
  return {
    status: statusFixture(runFixture("undone"), {
      seq,
      ...counts(3, 2, 0, 1),
      canUndo: false,
      undo: {
        restored: 2,
        trashedFolders: 0,
        left: [{ entryId: "e-1", name: "DEMO-009.wmv", reason: "moved_again" }],
        leftTotal: 1,
      },
    }),
    event: progressEvent("undone", 2, 3, { seq, moved: 0, failed: 1 }),
    summaryText: "已撤销 2 个番号，1 个没有全部撤销",
    detailText: "DEMO-009.wmv已被移动",
  };
}

describe("library organize review2 repairs (ORGUI2-1..6, LIB-B62..B66)", () => {
  const modes = ["done", "undone", "stopped_failed"] as const;
  const orders = ["status_first", "event_first"] as const;
  const matrix = modes.flatMap((mode) => orders.map((order) => [mode, order] as const));

  it.each(matrix)(
    "lib_b62_terminal_%s_delivers_one_card_when_%s",
    async (mode, order) => {
      const fake = mode === "undone"
        ? makePort({ status: statusFixture(runFixture("done"), { seq: 39, ...counts(3, 3, 3), canUndo: true }) })
        : makePort();
      let getModel: () => OrganizeModel;
      if (mode === "undone") {
        let model!: OrganizeModel;
        render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);
        await waitFor(() => expect(model.canUndo).toBe(true));
        getModel = () => model;
        await act(async () => { await model.undoRun(); });
        fake.emit(progressEvent("undoing", 1, 3, { seq: 40, moved: 0 }));
      } else {
        getModel = await openPlan(fake);
        await act(async () => { await getModel().start(); });
        fake.emit(progressEvent("running", 1, 3, { seq: 40, moved: 1 }));
      }

      const statusGate = deferred<OrganizeStatus>();
      vi.mocked(fake.port.organizeStatus).mockImplementation(() => statusGate.promise);
      const { status, event, summaryText, detailText } = terminalFixtures(mode, 41);

      if (order === "status_first") {
        // Trigger a status read before the event arrives, then settle status first.
        act(() => { getModel().setPopoverOpen(true); });
        await act(async () => { statusGate.resolve(status); });
        const card = (await screen.findByText(summaryText)).closest<HTMLElement>(".mp-batch-result")!;
        expect(card).toHaveTextContent(detailText);
        expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);

        // Now deliver the matching terminal event afterward: still exactly one card.
        fake.emit(event);
        await act(async () => undefined);
        expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);
        expect(card).toHaveTextContent(detailText);
      } else {
        // Deliver the terminal event first while status is still pending, then resolve status.
        fake.emit(event);
        await act(async () => { statusGate.resolve(status); });
        const card = (await screen.findByText(summaryText)).closest<HTMLElement>(".mp-batch-result")!;
        expect(card).toHaveTextContent(detailText);
        expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);
      }
    },
  );

  it("lib_b62_late_status_enriches_count_only_card_without_creating_a_second_card", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });
    fake.emit(progressEvent("running", 1, 3, { seq: 40, moved: 1 }));

    const lateStatus = deferred<OrganizeStatus>();
    vi.mocked(fake.port.organizeStatus)
      .mockImplementationOnce(() => lateStatus.promise)
      .mockRejectedValueOnce(new Error("terminal read failed"));

    // An independent status read starts while running; then the terminal event's own read fails.
    act(() => { getModel().setPopoverOpen(true); });
    const terminal = terminalFixtures("stopped_failed", 41);
    fake.emit(terminal.event);
    expect(await screen.findByText(terminal.summaryText)).toBeInTheDocument();
    expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);
    expect(document.querySelector(".mp-batch-result")).not.toHaveTextContent(terminal.detailText);

    // The independent status read resolves afterward with the list: enriches the open card once.
    await act(async () => { lateStatus.resolve(terminal.status); });
    expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);
    expect(document.querySelector(".mp-batch-result")).toHaveTextContent(terminal.detailText);
  });

  it("lib_b62_post_command_status_completing_before_event_delivers_one_card", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    const postStartStatus = deferred<OrganizeStatus>();
    vi.mocked(fake.port.organizeStatus).mockImplementationOnce(() => postStartStatus.promise);

    await act(async () => { await getModel().start(); });
    const terminal = terminalFixtures("done", 41);
    await act(async () => { postStartStatus.resolve(terminal.status); });

    const card = (await screen.findByText(terminal.summaryText)).closest<HTMLElement>(".mp-batch-result")!;
    expect(card).toHaveTextContent(terminal.detailText);
    expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);

    fake.emit(terminal.event);
    await act(async () => undefined);
    expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);
  });

  it.each(modes)("lib_b62_ended_%s_on_opening_gives_no_card", async (mode) => {
    const terminal = terminalFixtures(mode, 10);
    const fake = makePort({ status: terminal.status });
    let model!: OrganizeModel;
    render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);
    await waitFor(() => expect(model.run?.status).toBe(terminal.status.run?.status));
    expect(model.result).toBeNull();
    expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(0);
  });

  it("lib_b62_strict_mode_gives_one_card", async () => {
    const fake = makePort({
      status: statusFixture(runFixture("running"), { seq: 40, ...counts(3, 1, 1) }),
    });
    let model!: OrganizeModel;
    render(
      <StrictMode>
        <Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />
      </StrictMode>,
    );
    await waitFor(() => expect(model.run?.status).toBe("running"));

    const statusGate = deferred<OrganizeStatus>();
    vi.mocked(fake.port.organizeStatus).mockImplementation(() => statusGate.promise);
    const terminal = terminalFixtures("done", 41);
    act(() => { model.setPopoverOpen(true); });
    await act(async () => { statusGate.resolve(terminal.status); });
    fake.emit(terminal.event);
    await act(async () => undefined);

    expect(await screen.findByText(terminal.summaryText)).toBeInTheDocument();
    expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);
  });

  it("lib_b63_failed_terminal_read_after_resume_drops_old_and_active_lists_and_reopen_fetches_fresh", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });

    // Attempt 1 finishes stopped+failed with [A, B].
    fake.setStatus(runFixture("stopped", "failed"), {
      seq: 10,
      ...counts(3, 3, 1, 2),
      canUndo: true,
      issues: [issueA, issueB],
      issuesTotal: 2,
    });
    fake.emit(progressEvent("stopped", 3, 3, { seq: 10, moved: 1, failed: 2, errorCode: "failed" }));
    const firstCard = (await screen.findByText("已整理 1 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    await waitFor(() => expect(firstCard).toHaveTextContent("DEMO-001整理失败"));
    expect(firstCard).toHaveTextContent("DEMO-002目标位置已有同名文件夹");

    // Attempt 2 starts via 重试: old cache must be dropped.
    const postResumeStatus = statusFixture(runFixture("running"), {
      seq: 11,
      ...counts(3, 2, 1, 1),
      canUndo: false,
      issues: [issueA],
      issuesTotal: 1,
    });
    vi.mocked(fake.port.organizeStatus)
      .mockResolvedValueOnce(postResumeStatus) // active intermediate list must never be cached
      .mockRejectedValueOnce(new Error("read failed")) // terminal read for attempt 2 fails
      .mockResolvedValueOnce(statusFixture(runFixture("stopped", "failed"), {
        seq: 12,
        ...counts(3, 3, 2, 1),
        canUndo: true,
        issues: [issueB],
        issuesTotal: 1,
      }));

    fireEvent.click(within(firstCard).getByRole("button", { name: "重试" }));
    await waitFor(() => expect(fake.port.organizeResume).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(getModel().run?.status).toBe("running"));

    // Attempt 2 finishes with 1 failure (only B remains); its terminal read fails.
    fake.emit(progressEvent("stopped", 3, 3, { seq: 12, moved: 2, failed: 1, errorCode: "failed" }));
    const secondCard = (await screen.findByText("已整理 2 个番号，1 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(secondCard).not.toHaveTextContent("DEMO-001");

    // Dismiss and reopen via 查看结果: A must never appear, fresh read returns [B].
    fireEvent.click(within(secondCard).getByRole("button", { name: "关闭" }));
    await waitFor(() => expect(document.querySelector(".mp-batch-result")).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "整理未全部完成" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    fireEvent.click(within(popover).getByRole("button", { name: "查看结果" }));

    await waitFor(() => {
      const reopened = document.querySelector<HTMLElement>(".mp-batch-result");
      expect(reopened).toHaveTextContent("已整理 2 个番号，1 个没有完成");
      expect(reopened).toHaveTextContent("DEMO-002目标位置已有同名文件夹");
      expect(reopened).not.toHaveTextContent("DEMO-001");
    });
  });

  it("lib_b63_refused_resume_restores_cached_issues_and_newer_terminal_status_beats_discarded_read", async () => {
    // Part 1: refused resume restores cached issues for 查看结果 without extra read.
    const fake = makePort({
      status: statusFixture(runFixture("stopped", "failed"), {
        seq: 5,
        ...counts(3, 3, 1, 2),
        canUndo: true,
        issues: [issueA, issueB],
        issuesTotal: 2,
      }),
    });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(await screen.findByRole("button", { name: "整理未全部完成" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });

    vi.mocked(fake.port.organizeResume).mockRejectedValueOnce({ code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" });
    fireEvent.click(within(popover).getByRole("button", { name: "继续整理" }));
    await waitFor(() => expect(popover).toHaveTextContent("已有整理在进行"));

    const readsBeforeOpen = vi.mocked(fake.port.organizeStatus).mock.calls.length;
    fireEvent.click(within(popover).getByRole("button", { name: "查看结果" }));
    const card = (await screen.findByText("已整理 1 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card).toHaveTextContent("DEMO-001整理失败");
    expect(card).toHaveTextContent("DEMO-002目标位置已有同名文件夹");
    expect(vi.mocked(fake.port.organizeStatus).mock.calls.length).toBe(readsBeforeOpen);

    // Part 2: newer accepted terminal snapshot precedes an older discarded status read.
    cleanup();
    const fake2 = makePort();
    const getModel2 = await openPlan(fake2);
    await act(async () => { await getModel2().start(); });
    fake2.emit(progressEvent("running", 1, 3, { seq: 20, moved: 1 }));

    const olderRead = deferred<OrganizeStatus>();
    const newerRead = deferred<OrganizeStatus>();
    vi.mocked(fake2.port.organizeStatus)
      .mockImplementationOnce(() => olderRead.promise)
      .mockImplementationOnce(() => newerRead.promise);

    // Popover open starts olderRead while running; terminal event starts newerRead.
    act(() => { getModel2().setPopoverOpen(true); });
    fake2.emit(progressEvent("stopped", 3, 3, { seq: 21, moved: 2, failed: 1, errorCode: "failed" }));
    // Newer snapshot (seq 22) arrives first with [B], then olderRead (seq 21) is discarded.
    await act(async () => {
      newerRead.resolve(statusFixture(runFixture("stopped", "failed"), {
        seq: 22,
        ...counts(3, 3, 2, 1),
        canUndo: true,
        issues: [issueB],
        issuesTotal: 1,
      }));
    });
    const card2 = (await screen.findByText("已整理 2 个番号，1 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card2).toHaveTextContent("DEMO-002目标位置已有同名文件夹");

    await act(async () => {
      olderRead.resolve(statusFixture(runFixture("stopped", "failed"), {
        seq: 21,
        ...counts(3, 3, 2, 1),
        canUndo: true,
        issues: [issueA],
        issuesTotal: 1,
      }));
    });
    expect(card2).toHaveTextContent("DEMO-002目标位置已有同名文件夹");
    expect(card2).not.toHaveTextContent("DEMO-001");
  });

  it.each(["start", "resume", "undo"] as const)(
    "lib_b64_queued_stop_is_sent_after_unmount_for_%s_and_skipped_on_rejection",
    async (action) => {
      for (const outcome of ["resolve", "reject"] as const) {
        cleanup();
        const gate = deferred<{ runId: string }>();
        const initialStatus = action === "resume"
          ? statusFixture(runFixture("stopped", "stopped"), { seq: 5, ...counts(3, 1, 1), canUndo: true })
          : action === "undo"
            ? statusFixture(runFixture("done"), { seq: 5, ...counts(3, 3, 3), canUndo: true })
            : statusFixture(null);
        const fake = makePort({
          status: initialStatus,
          start: action === "start" ? vi.fn(() => gate.promise) : undefined,
        });
        if (action === "resume") vi.mocked(fake.port.organizeResume).mockImplementationOnce(() => gate.promise);
        if (action === "undo") vi.mocked(fake.port.organizeUndo).mockImplementationOnce(() => gate.promise);

        let model!: OrganizeModel;
        const rendered = render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);
        if (action === "start") {
          await act(async () => {
            await model.confirmSources([{ id: "root-a", name: "影库示例 A" }, { id: "root-b", name: "影库示例 B" }]);
          });
          await waitFor(() => expect(model.planComplete).toBe(true));
        } else if (action === "resume") {
          await waitFor(() => expect(model.canResume).toBe(true));
        } else {
          await waitFor(() => expect(model.canUndo).toBe(true));
        }

        act(() => {
          if (action === "start") void model.start();
          else if (action === "resume") void model.resume();
          else void model.undoRun();
        });
        act(() => { void model.stop(); });
        expect(fake.port.organizeStop).not.toHaveBeenCalled();

        rendered.unmount();

        await act(async () => {
          if (outcome === "resolve") gate.resolve({ runId: "run-77" });
          else gate.reject({ code: "request_conflict", messageKey: "ipc.request_conflict", retry: "none" });
        });

        if (outcome === "resolve") {
          expect(fake.port.organizeStop).toHaveBeenCalledTimes(1);
          expect(fake.port.organizeStop).toHaveBeenCalledWith({ expectedSessionId: SESSION, runId: "run-77" });
        } else {
          expect(fake.port.organizeStop).not.toHaveBeenCalled();
        }
      }
    },
  );

  it("lib_b65_option_change_during_source_replacement_does_not_keep_old_destination_and_explicit_dest_wins", async () => {
    const bLookup = deferred<{ items: ReturnType<typeof driveVideo>[]; nextCursor: null }>();
    const listDirectory = vi.fn(async ({ parentId }: { parentId: string | null }) => {
      if (parentId === "root-a") return { items: [driveVideo("va", "a.wmv")], nextCursor: null };
      if (parentId === "root-b") return bLookup.promise;
      return { items: [driveFolder("root-a", "A"), driveFolder("root-b", "B")], nextCursor: null };
    });
    const fake = makePort();
    let model!: OrganizeModel;
    render(<Host fake={fake} listDirectory={listDirectory as unknown as ReturnType<typeof makeListDirectory>} expose={(m) => { model = m; }} />);

    // Load A -> A first.
    await act(async () => { await model.confirmSources([{ id: "root-a", name: "A" }]); });
    await waitFor(() => expect(model.planComplete).toBe(true));
    expect(model.destination?.id).toBe("root-a");
    expect(fake.port.organizePlan).toHaveBeenCalledTimes(1);

    // Replace sources with B; while B's default destination lookup is pending, toggle allTogether.
    act(() => { void model.confirmSources([{ id: "root-b", name: "B" }]); });
    expect(model.destination).toBeNull();
    act(() => { model.changeAllTogether(false); });
    // Must not plan B against stale destination A.
    expect(fake.port.organizePlan).toHaveBeenCalledTimes(1);

    // Resolve B lookup: the only new plan must use B -> B with allTogether: false.
    await act(async () => { bLookup.resolve({ items: [driveVideo("vb", "b.wmv")], nextCursor: null }); });
    await waitFor(() => expect(model.planComplete).toBe(true));
    expect(fake.port.organizePlan).toHaveBeenCalledTimes(2);
    expect(fake.port.organizePlan).toHaveBeenLastCalledWith(expect.objectContaining({
      folderIds: ["root-b"],
      destinationId: "root-b",
      allTogether: false,
    }));

    // Starting sends the B -> B planId.
    const latestPlanId = model.plan!.planId;
    await act(async () => { await model.start(); });
    expect(fake.port.organizeStart).toHaveBeenCalledWith(expect.objectContaining({ planId: latestPlanId }));

    // Part 2: an explicit destination chosen during source replacement wins over the pending default.
    cleanup();
    const cLookup = deferred<{ items: ReturnType<typeof driveVideo>[]; nextCursor: null }>();
    const listDir2 = vi.fn(async ({ parentId }: { parentId: string | null }) => (
      parentId === "root-b" ? cLookup.promise : { items: [driveVideo("v", "a.wmv")], nextCursor: null }
    ));
    const fake2 = makePort();
    let model2!: OrganizeModel;
    render(<Host fake={fake2} listDirectory={listDir2 as unknown as ReturnType<typeof makeListDirectory>} expose={(m) => { model2 = m; }} />);
    await act(async () => { await model2.confirmSources([{ id: "root-a", name: "A" }]); });
    await waitFor(() => expect(model2.planComplete).toBe(true));

    act(() => { void model2.confirmSources([{ id: "root-b", name: "B" }]); });
    act(() => { model2.confirmDestination({ id: "root-c", name: "C" }); });
    await waitFor(() => expect(model2.planComplete).toBe(true));
    await act(async () => { cLookup.resolve({ items: [driveVideo("vb", "b.wmv")], nextCursor: null }); });
    expect(model2.destination?.id).toBe("root-c");
    expect(fake2.port.organizePlan).toHaveBeenLastCalledWith(expect.objectContaining({
      folderIds: ["root-b"],
      destinationId: "root-c",
    }));
  });

  it("lib_b66_each_choice_asks_at_once_keeps_loading_and_only_the_latest_plan_is_shown", async () => {
    const rows: OrganizeRow[] = Array.from({ length: 450 }, (_, index) => ({
      rowId: `demo|N-${index}`, key: { family: "demo", number: `N-${index}` }, decision: "pair", ticked: true,
      unitId: `u-${index}`, targetFolderName: `N-${index}.示例`,
      entries: [videoEntry(`v-${index}`, `N-${index}.wmv`), unitEntry(`u-${index}`, `N-${index}.示例`)],
    }));
    const firstPlanGate = deferred<void>();
    const secondPlanGate = deferred<void>();
    let planCallCount = 0;
    const fake = makePort({
      rows,
      pageSize: 200,
      onPlan: async () => {
        planCallCount += 1;
        if (planCallCount === 1) await firstPlanGate.promise;
        else if (planCallCount === 3) await secondPlanGate.promise;
      },
    });
    let model!: OrganizeModel;
    render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);

    // Choice A starts organizePlan (held open).
    act(() => { void model.confirmSources([{ id: "root-a", name: "A" }]); });
    await waitFor(() => expect(fake.port.organizePlan).toHaveBeenCalledTimes(1));
    expect(model.planState).toBe("loading");

    // Choice B and then Choice C arrive while A is in flight.
    act(() => { model.changeAllTogether(false); });
    act(() => { model.confirmDestination({ id: "root-b", name: "B" }); });

    // LIB-B68: each choice asks at once and does not wait for A; the dialog stays in loading state.
    expect(fake.port.organizePlan).toHaveBeenCalledTimes(3);
    expect(model.planState).toBe("loading");

    // Release A: core has ended it, loading stays on, and nothing further is asked.
    await act(async () => { firstPlanGate.resolve(); });
    expect(fake.port.organizePlan).toHaveBeenCalledTimes(3);
    expect(fake.port.organizePlan).toHaveBeenLastCalledWith(expect.objectContaining({
      destinationId: "root-b",
      allTogether: false,
    }));
    expect(model.planState).toBe("loading");

    // Release C: C is in the core's single-plan slot, pages cleanly and can start.
    await act(async () => { secondPlanGate.resolve(); });
    await waitFor(() => expect(model.planComplete).toBe(true));
    expect(model.planState).toBe("ready");
    expect(model.rows).toHaveLength(450);
    expect(fake.storedPlanId()).toBe(model.plan!.planId);

    await act(async () => { await model.start(); });
    expect(fake.port.organizeStart).toHaveBeenCalledWith(expect.objectContaining({ planId: model.plan!.planId }));
    expect(model.dialogError).toBe("");
  });

  it("lib_b66_an_answer_after_closing_the_dialog_or_changing_the_session_is_not_shown", async () => {
    // Part 1: closing the dialog.
    const gate1 = deferred<void>();
    const fake1 = makePort({ onPlan: () => gate1.promise });
    let model1!: OrganizeModel;
    render(<Host fake={fake1} listDirectory={makeListDirectory()} expose={(m) => { model1 = m; }} />);
    act(() => { void model1.confirmSources([{ id: "root-a", name: "A" }]); });
    await waitFor(() => expect(fake1.port.organizePlan).toHaveBeenCalledTimes(1));

    act(() => { model1.setDialogOpen(false); });
    await act(async () => { gate1.resolve(); });
    await act(async () => undefined);
    expect(fake1.port.organizePlan).toHaveBeenCalledTimes(1);
    expect(model1.plan).toBeNull();

    // Part 2: changing the session.
    cleanup();
    const gate2 = deferred<void>();
    const fake2 = makePort({ onPlan: () => gate2.promise });
    let model2!: OrganizeModel;
    const listDirectory = makeListDirectory();
    const rendered = render(<Host fake={fake2} listDirectory={listDirectory} sessionId="session-1" expose={(m) => { model2 = m; }} />);
    act(() => { void model2.confirmSources([{ id: "root-a", name: "A" }]); });
    await waitFor(() => expect(fake2.port.organizePlan).toHaveBeenCalledTimes(1));

    rendered.rerender(<Host fake={fake2} listDirectory={listDirectory} sessionId="session-2" expose={(m) => { model2 = m; }} />);
    await act(async () => { gate2.resolve(); });
    await act(async () => undefined);
    expect(fake2.port.organizePlan).toHaveBeenCalledTimes(1);
    expect(model2.plan).toBeNull();
  });

  it("lib_b68_after_closing_a_loading_dialog_other_folders_ask_at_once_and_only_their_answer_is_shown", async () => {
    const olderGate = deferred<void>();
    const newerGate = deferred<void>();
    const fake = makePort({ onPlan: ({ folderIds }) => (folderIds[0] === "root-a" ? olderGate.promise : newerGate.promise) });
    let model!: OrganizeModel;
    render(<Host fake={fake} listDirectory={makeListDirectory()} expose={(m) => { model = m; }} />);
    act(() => { void model.confirmSources([{ id: "root-a", name: "A" }]); });
    await waitFor(() => expect(fake.port.organizePlan).toHaveBeenCalledTimes(1));

    act(() => { model.setDialogOpen(false); });
    act(() => { void model.confirmSources([{ id: "root-b", name: "B" }]); });
    await waitFor(() => expect(fake.port.organizePlan).toHaveBeenCalledTimes(2));
    expect(fake.port.organizePlan).toHaveBeenLastCalledWith(expect.objectContaining({ folderIds: ["root-b"], destinationId: "root-b" }));

    // The older answer changes nothing, neither as a plan nor as an error.
    await act(async () => { olderGate.resolve(); });
    expect(model.planState).toBe("loading");
    expect(model.dialogError).toBe("");
    expect(model.plan).toBeNull();

    await act(async () => { newerGate.resolve(); });
    await waitFor(() => expect(model.planComplete).toBe(true));
    expect(model.plan!.destinationId).toBe("root-b");
    expect(fake.storedPlanId()).toBe(model.plan!.planId);
    expect(fake.port.organizePlan).toHaveBeenCalledTimes(2);
  });

  it("orgui2_6_ipc_failed_maps_to_dedicated_copy_in_error_and_refusal_text", () => {
    expect(organizeErrorText("ipc_failed")).toBe("整理请求未完成，请重试");
    expect(organizeErrorText("ipc_failed")).not.toBe(text.fallbackReason);
    expect(organizeRefusalText({ code: "ipc_failed" }, "fallback")).toBe("整理请求未完成，请重试");
    expect(organizeRefusalText({ code: "unknown_future_code" }, "fallback")).toBe("fallback");
  });
});
