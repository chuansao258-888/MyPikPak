// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { useOrganize, type OrganizeModel } from "../../src/features/library/organize/useOrganize";
import { OrganizeFlow } from "../../src/features/library/organize/OrganizeFlow";
import { OrganizeResultNotice } from "../../src/features/library/organize/OrganizeResultNotice";
import { OrganizeRunPanel } from "../../src/features/library/organize/OrganizeRunPanel";
import { LibraryMenus } from "../../src/features/library/components/LibraryMenus";
import { ScrapeProgress } from "../../src/features/library/components/ScrapeProgress";
import type { ScrapeJob } from "../../src/features/library/scrapeJob";
import { useScrapeJob } from "./support/scrapeJob";
import {
  formatOrganizeClock,
  organizeErrorText,
  organizeReasonText,
  organizeRowSummary,
  organizeRowTitle,
  organizeRunView,
  splitOrganizeRows,
} from "../../src/features/library/organize/reasons";
import type {
  LibraryPort,
  OrganizePlan,
  OrganizeProgress,
  OrganizeRow,
  OrganizeRun,
  OrganizeStatus,
} from "../../src/domain/library";
import { ORGANIZE_PLAN_PAGE_LIMIT } from "../../src/domain/library";
import { syntheticOrganize } from "../../preview/scenarios/libraryOrganize";
import type { DriveEntry } from "../../src/domain/drive";
import { zhCN } from "../../src/locales/zh-CN";

const SESSION = "session-organize";
const ACCOUNT = "account-organize";
const text = zhCN.library.organize;

const videoEntry = (id: string, name: string) => ({ entryId: id, parentId: "root-a", name, kind: "video" as const, sizeBytes: 900_000_000 });
const unitEntry = (id: string, name: string) => ({ entryId: id, parentId: "root-b", name, kind: "unit" as const, sizeBytes: null });

function fixtureRows(): OrganizeRow[] {
  return [
    { rowId: "demo|DEMO-001", key: { family: "demo", number: "DEMO-001" }, decision: "pair", ticked: true, unitId: "u1", targetFolderName: "DEMO-001.示例作品.女優", entries: [videoEntry("v1", "(示例)(DEMO-001)示例作品.wmv"), unitEntry("u1", "DEMO-001.示例作品.女優")] },
    { rowId: "demo|DEMO-002", key: { family: "demo", number: "DEMO-002" }, decision: "own_folder", ticked: true, targetFolderName: "DEMO-002 示例作品", entries: [videoEntry("v2", "(示例)(DEMO-002)示例作品.wmv")] },
    { rowId: "demo|DEMO-003", key: { family: "demo", number: "DEMO-003" }, decision: "move_only", ticked: true, unitId: "u3", targetFolderName: "DEMO-003.示例作品.女優", entries: [unitEntry("u3", "DEMO-003.示例作品.女優")] },
    { rowId: "demo|DEMO-901", key: { family: "demo", number: "DEMO-901" }, decision: "left_out", reason: "several_units", ticked: false, entries: [unitEntry("u9a", "DEMO-901.A"), unitEntry("u9b", "DEMO-901.B")] },
    { rowId: "demo|DEMO-903", key: { family: "demo", number: "DEMO-903" }, decision: "left_out", reason: "name_taken", ticked: false, entries: [videoEntry("v9", "(示例)(DEMO-903)示例作品.wmv")] },
    {
      rowId: "demo|DEMO-911", key: { family: "demo", number: "DEMO-911" }, decision: "left_out", reason: "same_number_different_name", ticked: false, shape: "pair", unitId: "u911", targetFolderName: "DEMO-911.另一个标题.另一个女優",
      entries: [videoEntry("v911", "(示例)(DEMO-911)完全不同的标题.wmv"), unitEntry("u911", "DEMO-911.另一个标题.另一个女優")],
      mismatch: { unitName: "DEMO-911.另一个标题.另一个女優", looseName: "(示例)(DEMO-911)完全不同的标题.wmv", better: { family: "demo", number: "DEMO-921" } },
    },
    {
      rowId: "demo|DEMO-912", key: { family: "demo", number: "DEMO-912" }, decision: "left_out", reason: "same_number_different_name", ticked: false, shape: "pair", unitId: "u912", targetFolderName: "DEMO-912.另一个标题.另一个女優",
      entries: [videoEntry("v912", "(示例)(DEMO-912)完全不同的标题.wmv"), unitEntry("u912", "DEMO-912.另一个标题.另一个女優")],
      mismatch: { unitName: "DEMO-912.另一个标题.另一个女優", looseName: "(示例)(DEMO-912)完全不同的标题.wmv", better: null },
    },
  ];
}

function fixturePlan(rows: OrganizeRow[], extra: Partial<OrganizePlan> = {}): OrganizePlan {
  const ready = rows.filter((row) => row.decision !== "left_out").length;
  return {
    planId: "plan-1", destinationId: "root-a", allTogether: true,
    total: rows.length, ready, leftOut: rows.length - ready,
    rows, nextCursor: null, notices: [], metadataKept: [], ...extra,
  };
}

const statusFixture = (run: OrganizeRun | null, extra: Partial<OrganizeStatus> = {}): OrganizeStatus => ({
  seq: 0,
  run,
  counts: { total: 0, done: 0, moved: 0, skipped: 0, failed: 0 },
  currentName: null,
  canUndo: false,
  issues: [],
  issuesTotal: 0,
  undo: { restored: 0, trashedFolders: 0, left: [], leftTotal: 0 },
  ...extra,
});

const counts = (total: number, done: number, moved: number, failed = 0, skipped = 0) => ({ counts: { total, done, moved, failed, skipped } });

const runFixture = (status: OrganizeRun["status"], errorCode: string | null = null, extra: Partial<OrganizeRun> = {}): OrganizeRun => ({
  runId: "run-1", planId: "plan-1", status, destinationId: "root-a", allTogether: true,
  createdAt: 1, startedAt: 1, updatedAt: 1, finishedAt: null, errorCode, resumeAt: null, ...extra,
});

const progressEvent = (status: OrganizeProgress["status"], done: number, total: number, extra: Partial<OrganizeProgress> = {}): OrganizeProgress => ({
  sessionId: SESSION, runId: "run-1", seq: 1, status, total, done, moved: done, skipped: 0, failed: 0, errorCode: null, ...extra,
});

interface FakePort {
  port: LibraryPort;
  emit: (event: OrganizeProgress) => void;
  plan: OrganizePlan;
  setStatus: (run: OrganizeRun | null, extra?: Partial<OrganizeStatus>) => void;
}

function makePort(options: {
  rows?: OrganizeRow[];
  planExtra?: Partial<OrganizePlan>;
  start?: LibraryPort["organizeStart"];
  status?: OrganizeStatus;
  pageSize?: number;
} = {}): FakePort {
  const handlers = new Set<(event: OrganizeProgress) => void>();
  const rows = options.rows ?? fixtureRows();
  const plan = fixturePlan(rows, options.planExtra);
  let status = options.status ?? statusFixture(null);
  let emittedSeq = status.seq;
  let runningUntilEmit = false;
  const pageSize = options.pageSize ?? 500;
  const port = {
    organizePlan: vi.fn(async () => ({ ...plan, rows: rows.slice(0, pageSize), nextCursor: rows.length > pageSize ? String(pageSize) : null })),
    organizePlanPage: vi.fn(async ({ cursor, limit }: { cursor?: string | null; limit: number }) => {
      const start = cursor ? Number(cursor) : 0;
      return { rows: rows.slice(start, start + limit), nextCursor: start + limit < rows.length ? String(start + limit) : null };
    }),
    organizeStart: options.start ?? vi.fn(async () => {
      runningUntilEmit = true;
      return { runId: "run-1" };
    }),
    organizeStatus: vi.fn(async () => {
      const seq = Math.max(status.seq, emittedSeq);
      if (runningUntilEmit) {
        const base = status.run ?? runFixture("running");
        return { ...status, seq, run: { ...base, status: "running", errorCode: null, resumeAt: null } };
      }
      return { ...status, seq };
    }),
    organizeStop: vi.fn(async () => undefined),
    organizeResume: vi.fn(async () => {
      runningUntilEmit = true;
      return { runId: status.run?.runId ?? "run-1" };
    }),
    organizeUndo: vi.fn(async () => {
      if (status.run) status = { ...status, run: { ...status.run, status: "undoing", errorCode: null, resumeAt: null }, canUndo: false };
      return { runId: status.run?.runId ?? "run-1" };
    }),
    onOrganizeProgress: vi.fn(async (handler: (event: OrganizeProgress) => void) => {
      handlers.add(handler);
      return () => handlers.delete(handler);
    }),
    onScrapeProgress: vi.fn(async () => () => undefined),
    onWriteProgress: vi.fn(async () => () => undefined),
    writeOpsList: vi.fn(async () => []),
    scrapeStatus: vi.fn(async () => ({ jobId: "", total: 0, done: 0, matched: 0, waiting: 0 })),
    scrapeResults: vi.fn(async () => ({ rows: [], nextCursor: null })),
    subtitleStatus: vi.fn(async () => []),
  } as unknown as LibraryPort;
  return {
    port,
    plan,
    emit: (event) => act(() => {
      runningUntilEmit = false;
      emittedSeq = Math.max(emittedSeq, event.seq);
      for (const handler of handlers) handler(event);
    }),
    setStatus: (run, extra = {}) => { status = statusFixture(run, { seq: emittedSeq, ...extra }); },
  };
}

const driveFolder = (id: string, name: string): DriveEntry => ({ id, name, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false });
const driveVideo = (id: string, name: string): DriveEntry => ({ id, name, kind: "file", category: "video", sizeBytes: 1, modifiedAt: null, starred: false });

function makeListDirectory(videosIn: string[] = ["root-a"]) {
  return vi.fn(async ({ parentId }: { parentId: string | null }) => ({
    items: parentId === null
      ? [driveFolder("root-a", "影库示例 A"), driveFolder("root-b", "影库示例 B")]
      : videosIn.includes(parentId) ? [driveVideo(`${parentId}-video`, "示例视频.wmv")] : [],
    nextCursor: null,
  }));
}

function Host({ fake, listDirectory, expose }: { fake: FakePort; listDirectory: ReturnType<typeof makeListDirectory>; expose?: (model: OrganizeModel) => void }) {
  const model = useOrganize(fake.port, SESSION, { listDirectory, resolveFolder: async (id) => ({ name: id, path: `云盘 / ${id}` }) });
  expose?.(model);
  const job = useScrapeJob(fake.port, SESSION, async () => undefined, []);
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  return (
    <>
      <button type="button" data-testid="menu-anchor" onClick={(event) => setAnchor(anchor ? null : event.currentTarget)}>⋯</button>
      <LibraryMenus
        menuAnchor={anchor}
        onCloseMenu={() => setAnchor(null)}
        compactImport={false}
        opsCount={0}
        jobOpen={false}
        onImport={() => undefined}
        onViewProgress={() => undefined}
        onManage={() => undefined}
        onOrganize={() => { setAnchor(null); model.openOrganize(); }}
        organizeActions={model.menuActions.map((action) => ({ ...action, onClick: () => { setAnchor(null); action.onClick(); } }))}
        context={null}
        selectedCount={0}
        onCloseContext={() => undefined}
        actionGroups={[]}
      />
      <ScrapeProgress
        job={job}
        open={model.popoverOpen}
        onOpenChange={model.setPopoverOpen}
        organize={{
          visible: model.progressVisible,
          label: model.progressLabel,
          failed: model.progressFailed,
          panelLabel: text.panel,
          section: <OrganizeRunPanel model={model} />,
        }}
      />
      <OrganizeFlow model={model} sessionId={SESSION} accountKey={ACCOUNT} listDirectory={listDirectory} />
      <OrganizeResultNotice model={model} />
      {model.error && <div role="alert">{model.error}</div>}
    </>
  );
}

async function openPlan(fake: FakePort, listDirectory = makeListDirectory(), readyCount = 3) {
  let model: OrganizeModel | undefined;
  render(<Host fake={fake} listDirectory={listDirectory} expose={(m) => { model = m; }} />);
  await act(async () => {
    await model!.confirmSources([{ id: "root-a", name: "影库示例 A" }, { id: "root-b", name: "影库示例 B" }]);
  });
  await waitFor(() => expect(screen.getByRole("button", { name: text.start(readyCount) })).toBeEnabled());
  return () => model!;
}

beforeEach(() => {
  localStorage.clear();
});
afterEach(cleanup);

describe("library organize page (LIB-B34..B47)", () => {
  it.each([
    ["an old failed write", { progressFailed: true, lookup: { visible: false, running: false }, writeProgress: { running: false } }, "正在整理"],
    ["a finished look-up", { progressFailed: false, lookup: { visible: true, running: false }, writeProgress: { running: false } }, "正在整理"],
    ["a running look-up", { progressFailed: false, lookup: { visible: true, running: true }, writeProgress: { running: false } }, "刮削在进行"],
    ["a running write", { progressFailed: false, lookup: { visible: false, running: false }, writeProgress: { running: true } }, "刮削在进行"],
    ["a running write beside results that wait", { progressFailed: false, lookup: { visible: true, running: false }, writeProgress: { running: true } }, "刮削在进行"],
  ])("lib_b34_the_header_button_names_what_runs_next_to_%s", (_name, state, label) => {
    const job = { ops: [], progressVisible: true, progressLabel: "刮削在进行", progressRows: [], progressError: "", ...state } as unknown as ScrapeJob;
    render(<ScrapeProgress job={job} organize={{ visible: true, label: "正在整理", failed: false, panelLabel: "整理进度", section: null }} />);
    expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
  });

  it("lib_b34_menu_entry_opens_the_shared_source_picker", async () => {
    const fake = makePort();
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(screen.getByRole("menuitem", { name: "整理文件夹…" }));
    expect(await screen.findByRole("dialog", { name: "选择要整理的文件夹" })).toBeInTheDocument();
  });

  it("lib_b34_default_destination_is_the_first_picked_folder_with_loose_videos", async () => {
    const fake = makePort();
    const listDirectory = makeListDirectory(["root-b"]);
    const getModel = await openPlan(fake, listDirectory);
    expect(fake.port.organizePlan).toHaveBeenCalledWith(expect.objectContaining({ destinationId: "root-b", folderIds: ["root-a", "root-b"] }));
    expect(getModel().destination?.id).toBe("root-b");
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    expect(within(dialog).getByText("云盘 / root-b")).toBeInTheDocument();
  });

  it("lib_b34_destination_change_replans", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => {
      getModel().confirmDestination({ id: "root-b", name: "影库示例 B" });
    });
    await waitFor(() => expect(fake.port.organizePlan).toHaveBeenCalledWith(expect.objectContaining({ destinationId: "root-b" })));
  });

  it("lib_b34_button_names_the_folder_count_and_enter_means_yes", async () => {
    const fake = makePort();
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    expect(within(dialog).getByRole("button", { name: "开始整理 3 个文件夹" })).toBeEnabled();
    fireEvent.keyDown(dialog, { key: "Enter" });
    await waitFor(() => expect(fake.port.organizeStart).toHaveBeenCalledWith(expect.objectContaining({ planId: "plan-1" })));
  });

  it("lib_b34_enter_in_a_text_field_never_starts_the_run", async () => {
    const fake = makePort();
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(screen.getByRole("menuitem", { name: "整理文件夹…" }));
    const picker = await screen.findByRole("dialog", { name: "选择要整理的文件夹" });
    const search = within(picker).getByRole("searchbox");
    fireEvent.change(search, { target: { value: "示例" } });
    fireEvent.keyDown(search, { key: "Enter" });
    expect(fake.port.organizeStart).not.toHaveBeenCalled();
  });

  it("lib_b36_every_decision_renders_its_own_row", async () => {
    const fake = makePort();
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    expect(within(dialog).getByText(/1 个视频 \+ 1 个套图 → 云盘 \/ root-a \/ DEMO-001/)).toBeInTheDocument();
    expect(within(dialog).getByText(/1 个视频 → 新文件夹 云盘 \/ root-a \/ DEMO-002/)).toBeInTheDocument();
    expect(within(dialog).getByText(/1 个套图 → 云盘 \/ root-a \/ DEMO-003/)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "不处理 4" }));
    expect(within(dialog).getByText("有两个套图文件夹，不确定用哪个")).toBeInTheDocument();
    expect(within(dialog).getByText("目标位置已有同名文件夹")).toBeInTheDocument();
  });

  it("lib_b37_untick_shows_in_the_same_frame_and_start_sends_the_selection", async () => {
    const fake = makePort();
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "整理 DEMO-001 · 示例作品.女優" }));
    expect(within(dialog).getByRole("button", { name: "开始整理 2 个文件夹" })).toBeEnabled();
    fireEvent.click(within(dialog).getByRole("button", { name: "开始整理 2 个文件夹" }));
    await waitFor(() => expect(fake.port.organizeStart).toHaveBeenCalledWith(expect.objectContaining({
      selectedRowIds: ["demo|DEMO-002", "demo|DEMO-003"],
    })));
  });

  it("lib_b37_the_page_says_why_a_folder_is_left_out", async () => {
    const fake = makePort({ planExtra: { notices: [{ folderId: "root-b", name: "影库示例 B", reason: "incomplete_index" }] } });
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    expect(within(dialog).getByText(/影库示例 B：文件夹还没有索引完/)).toBeInTheDocument();
  });

  it("lib_b68_a_folder_that_was_not_read_offers_重试_which_asks_for_the_preview_again", async () => {
    const fake = makePort({ planExtra: { notices: [{ folderId: "root-b", name: "影库示例 B", reason: "incomplete_index" }] } });
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    let answer: (plan: OrganizePlan) => void = () => undefined;
    vi.mocked(fake.port.organizePlan).mockClear();
    vi.mocked(fake.port.organizePlan).mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
    fireEvent.click(within(dialog).getByRole("button", { name: "重试" }));
    expect(within(dialog).getByText("正在读取文件夹…")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "重试" })).toBeDisabled();
    expect(fake.port.organizePlan).toHaveBeenCalledTimes(1);
    expect(fake.port.organizePlan).toHaveBeenCalledWith(expect.objectContaining({ folderIds: ["root-a", "root-b"], destinationId: "root-a" }));
    await act(async () => answer({ ...fake.plan, notices: [] }));
    expect(within(dialog).queryByRole("button", { name: "重试" })).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/文件夹还没有索引完/)).not.toBeInTheDocument();
    expect(within(dialog).getByText(/1 个视频 \+ 1 个套图/)).toBeInTheDocument();
  });

  it("lib_b68_other_notices_have_no_重试", async () => {
    const fake = makePort({ planExtra: { notices: [{ folderId: "root-b", name: "影库示例 B", reason: "depth_ended" }] } });
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    expect(within(dialog).queryByRole("button", { name: "重试" })).not.toBeInTheDocument();
  });

  it("lib_b37_1600_groups_scroll_through_the_shared_virtualization", async () => {
    const rows: OrganizeRow[] = Array.from({ length: 1600 }, (_, index) => ({
      rowId: `demo|N-${index}`, key: { family: "demo", number: `N-${index}` }, decision: "pair", ticked: true,
      unitId: `u-${index}`, targetFolderName: `N-${index}.示例作品.女優`,
      entries: [videoEntry(`v-${index}`, `N-${index}.wmv`), unitEntry(`u-${index}`, `N-${index}.示例作品.女優`)],
    }));
    const fake = makePort({ rows, pageSize: 200 });
    await openPlan(fake, makeListDirectory(), 1600);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    const rendered = dialog.querySelectorAll(".mp-organize-row");
    expect(rendered.length).toBeGreaterThan(0);
    expect(rendered.length).toBeLessThan(60);
  });

  it("lib_b38_a_changed_group_reads_已改变", () => {
    expect(organizeReasonText("changed")).toBe("已改变");
    const row = { ...fixtureRows()[3]!, reason: "changed" };
    expect(organizeRowSummary(row, "云盘")).toBe("已改变");
  });

  it("lib_b39_after_a_restart_an_unfinished_run_offers_继续整理", async () => {
    const fake = makePort({ status: statusFixture(runFixture("stopped", "stopped"), { ...counts(2, 1, 1), canUndo: true }) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    expect(await screen.findByRole("menuitem", { name: "继续整理" })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "撤销上次整理" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("menuitem", { name: "继续整理" }));
    await waitFor(() => expect(fake.port.organizeResume).toHaveBeenCalledWith({ expectedSessionId: SESSION }));
    expect(screen.getByRole("button", { name: "正在整理" })).toBeInTheDocument();
  });

  it("lib_b39_older_progress_events_are_dropped", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });
    fake.emit(progressEvent("running", 10, 30, { seq: 5 }));
    fake.emit(progressEvent("running", 4, 30, { seq: 3 }));
    expect(getModel().progress?.done).toBe(10);
  });

  it("lib_b40_undo_is_offered_in_the_result_and_the_menu", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });
    fake.setStatus(runFixture("done"), { ...counts(3, 3, 3), canUndo: true });
    fake.emit(progressEvent("done", 3, 3, { seq: 2 }));
    const undoButtons = await screen.findAllByRole("button", { name: "撤销" });
    expect(undoButtons.length).toBeGreaterThan(0);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    expect(screen.getByRole("menuitem", { name: "撤销上次整理" })).toBeInTheDocument();
    fireEvent.click(undoButtons[0]!);
    await waitFor(() => expect(fake.port.organizeUndo).toHaveBeenCalledWith({ expectedSessionId: SESSION }));
  });

  it("lib_b41_the_preview_says_scraped_metadata_stays", async () => {
    const fake = makePort({ planExtra: { metadataKept: [{ folderId: "u1", name: "DEMO-001.示例作品.女優" }] } });
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    expect(within(dialog).getByText("1 个文件夹的已刮削信息会保留")).toBeInTheDocument();
  });

  it("lib_b42_mismatch_pairs_stand_unticked_in_their_own_group_with_both_names", async () => {
    const fake = makePort();
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    fireEvent.click(within(dialog).getByRole("button", { name: "不处理 4" }));
    expect(within(dialog).getByRole("heading", { name: "番号相同，名称不同" })).toBeInTheDocument();
    expect(within(dialog).getByRole("heading", { name: "不处理的文件夹" })).toBeInTheDocument();
    const mismatchRow = dialog.querySelector('[data-row-id="demo|DEMO-911"]')!;
    const checkbox = within(mismatchRow as HTMLElement).getByRole("checkbox");
    expect(checkbox).not.toBeChecked();
    expect(mismatchRow).toHaveTextContent("DEMO-911.另一个标题.另一个女優");
    expect(mismatchRow).toHaveTextContent("(示例)(DEMO-911)完全不同的标题.wmv");
    expect(mismatchRow).toHaveTextContent("更像 DEMO-921");
    fireEvent.click(checkbox);
    expect(within(dialog).getByRole("button", { name: "开始整理 4 个文件夹" })).toBeEnabled();
    fireEvent.click(within(dialog).getByRole("button", { name: "开始整理 4 个文件夹" }));
    await waitFor(() => expect(fake.port.organizeStart).toHaveBeenCalledWith(expect.objectContaining({
      selectedRowIds: expect.arrayContaining(["demo|DEMO-911"]),
    })));
  });

  it("lib_b43_a_pair_with_one_sided_names_is_ticked_without_a_mark", async () => {
    const fake = makePort();
    await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    const row = dialog.querySelector('[data-row-id="demo|DEMO-001"]')!;
    expect(within(row as HTMLElement).getByRole("checkbox")).toBeChecked();
    expect(row).not.toHaveTextContent("番号相同，名称不同");
    const groups = splitOrganizeRows(fixtureRows());
    expect(groups.ready.map((item) => item.rowId)).toContain("demo|DEMO-001");
    expect(groups.mismatch.map((item) => item.rowId)).not.toContain("demo|DEMO-001");
  });

  it("lib_b45_the_rate_limit_wait_names_the_time_and_stop_works_in_it", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });
    fake.setStatus(runFixture("running", "rate_limited", { resumeAt: Date.now() + 118_000 }));
    fake.emit(progressEvent("running", 6, 30, { seq: 2, errorCode: "rate_limited" }));
    fireEvent.click(screen.getByRole("button", { name: "正在整理" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    await waitFor(() => expect(popover).toHaveTextContent(/服务器要求放慢速度，1:5[78] 后自动继续/));
    fireEvent.click(within(popover).getByRole("button", { name: "停止" }));
    await waitFor(() => expect(fake.port.organizeStop).toHaveBeenCalledWith({ expectedSessionId: SESSION, runId: "run-1" }));
    expect(formatOrganizeClock(118_000)).toBe("1:58");
  });

  it("lib_b46_undo_is_a_run_with_progress_stop_and_继续撤销", async () => {
    const fake = makePort({ status: statusFixture(runFixture("done"), { ...counts(2, 2, 2), canUndo: true }) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "撤销上次整理" }));
    await waitFor(() => expect(fake.port.organizeUndo).toHaveBeenCalled());
    expect(screen.getByRole("button", { name: "正在撤销" })).toBeInTheDocument();
    fake.emit(progressEvent("undoing", 1, 2, { seq: 1, moved: 0 }));
    fake.setStatus(runFixture("undoing", "stopped"), counts(2, 1, 0));
    fake.emit(progressEvent("undoing", 1, 2, { seq: 2, moved: 0, errorCode: "stopped" }));
    fireEvent.click(screen.getByTestId("menu-anchor"));
    expect(screen.getByRole("menuitem", { name: "继续撤销" })).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: "继续整理" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "撤销已停止" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    expect(within(popover).getByRole("button", { name: "继续撤销" })).toBeInTheDocument();
    expect(within(popover).queryByRole("button", { name: "继续整理" })).toBeNull();
    fireEvent.click(within(popover).getByRole("button", { name: "继续撤销" }));
    await waitFor(() => expect(fake.port.organizeUndo).toHaveBeenCalledTimes(2));
  });

  it("lib_b47_every_reason_code_has_a_text_and_an_unknown_code_never_shows", () => {
    for (const code of Object.keys(text.reasons)) {
      const value = organizeReasonText(code);
      expect(value.length).toBeGreaterThan(0);
      expect(value).not.toBe(code);
    }
    expect(organizeReasonText("name_taken")).toBe("目标位置已有同名文件夹");
    expect(organizeReasonText("destination_missing")).toBe("目标文件夹已不存在");
    expect(organizeReasonText("changed")).toBe("已改变");
    expect(organizeReasonText("a_code_from_the_future")).toBe(text.fallbackReason);
    expect(organizeReasonText(null)).toBe(text.fallbackReason);
    expect(organizeRunView(runFixture("undoing", "stopped"))).toBe("undoStopped");
    expect(organizeRunView(runFixture("running", "rate_limited"))).toBe("waiting");
  });

  it.each([
    "failed", "outcome_unknown", "changed", "unfinished_write", "name_taken", "destination_missing",
    "storage_failed", "rate_limited", "rate_limited:60000", "not_indexed", "several_units", "left",
    "interrupted", "stopped", "drive_timeout", "drive_invalid_response", "permission_denied", "too_many_failures",
  ])("lib_b47_the_wire_code_%s_has_a_text_of_its_own", (code) => {
    expect(organizeReasonText(code)).not.toBe(text.fallbackReason);
    expect(organizeReasonText(code)).not.toContain(code);
    expect(organizeErrorText(code)).not.toBe(text.fallbackReason);
  });

  it("lib_b47_a_rate_limit_with_its_wait_reads_like_rate_limited", () => {
    expect(organizeReasonText("rate_limited:60000")).toBe(organizeReasonText("rate_limited"));
    expect(organizeErrorText("rate_limited:60000")).toBe(organizeErrorText("rate_limited"));
    expect(organizeRunView(runFixture("running", "rate_limited:60000"))).toBe("waiting");
    expect(organizeReasonText("left")).toBe("没有移动");
  });

  it("lib_b47_the_result_says_the_general_sentence_for_an_unknown_code_and_keeps_outcome_unknown", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    fake.setStatus(runFixture("done"), {
      ...counts(2, 2, 0, 2),
      issues: [
        { groupKey: "demo|DEMO-011", name: "DEMO-011", outcome: "failed", reason: "a_code_from_the_future" },
        { groupKey: "demo|DEMO-012", name: "DEMO-012", outcome: "failed", reason: "outcome_unknown" },
      ],
      issuesTotal: 2,
    });
    await finishWith(fake, getModel, progressEvent("done", 2, 2, { seq: 2, moved: 0, failed: 2 }));
    const card = (await screen.findByText("已整理 0 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card).toHaveTextContent(`DEMO-011${text.fallbackReason}`);
    expect(card).not.toHaveTextContent("a_code_from_the_future");
    expect(card).toHaveTextContent("1 个结果未知");
    expect(card).toHaveTextContent("DEMO-012结果未知，需要核对");
  });

  it("lib_ux01_start_shows_running_in_the_same_frame_and_rolls_back_with_an_error", async () => {
    let refuse!: (reason?: unknown) => void;
    const start = vi.fn(() => new Promise<{ runId: string }>((_resolve, reject) => { refuse = reject; }));
    const fake = makePort({ start: start as unknown as LibraryPort["organizeStart"] });
    const getModel = await openPlan(fake);
    const dialog = screen.getByRole("dialog", { name: "整理文件夹" });
    fireEvent.click(within(dialog).getByRole("button", { name: "开始整理 3 个文件夹" }));
    expect(screen.getByRole("button", { name: "正在整理" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "整理文件夹" })).toBeNull();
    await act(async () => { refuse({ code: "ipc_failed", messageKey: "ipc.failed", retry: "manual" }); });
    expect(await screen.findByRole("dialog", { name: "整理文件夹" })).toBeInTheDocument();
    expect(screen.getByText("整理请求未完成，请重试")).toBeInTheDocument();
    expect(getModel().progressVisible).toBe(false);
  });

  it("lib_b34_closing_the_dialog_keeps_the_run_in_the_header_popover", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });
    expect(screen.queryByRole("dialog", { name: "整理文件夹" })).toBeNull();
    const button = screen.getByRole("button", { name: "正在整理" });
    fake.emit(progressEvent("running", 6, 30, { seq: 1 }));
    fireEvent.click(button);
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    expect(popover).toHaveTextContent("正在整理 6 / 30");
    expect(popover).toHaveTextContent("可以关闭这个面板，整理会继续");
    expect(within(popover).getByRole("button", { name: "停止" })).toBeInTheDocument();
    fireEvent.click(within(popover).getByRole("button", { name: "停止" }));
    await waitFor(() => expect(fake.port.organizeStop).toHaveBeenCalled());
  });

  it("lib_b72_running_undo_shows_undo_background_hint", async () => {
    const fake = makePort({ status: statusFixture(runFixture("undoing"), counts(10, 3, 7)) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(await screen.findByRole("button", { name: "正在撤销" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    expect(popover).toHaveTextContent("正在撤销 3 / 10");
    expect(popover).toHaveTextContent("可以关闭这个面板，撤销会继续");
    expect(popover).not.toHaveTextContent("可以关闭这个面板，整理会继续");
  });

  async function finishWith(fake: FakePort, getModel: () => OrganizeModel, event: OrganizeProgress) {
    await act(async () => { await getModel().start(); });
    fake.emit(event);
  }

  it("lib_b52_b53_the_panel_reads_counts_and_the_current_name_from_the_status", async () => {
    const fake = makePort({ status: statusFixture(runFixture("running"), { ...counts(30, 7, 6, 1), currentName: "DEMO-008" }) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(await screen.findByRole("button", { name: "正在整理" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    expect(popover).toHaveTextContent("正在整理 7 / 30");
    expect(popover).toHaveTextContent("正在移动 DEMO-008");
  });

  it("lib_b53_canUndo_of_the_status_decides_the_undo_entry", async () => {
    const fake = makePort({ status: statusFixture(runFixture("done"), { ...counts(2, 2, 2), canUndo: false }) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    await waitFor(() => expect(fake.port.organizeStatus).toHaveBeenCalled());
    await act(async () => undefined);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    expect(screen.queryByRole("menuitem", { name: "撤销上次整理" })).toBeNull();
  });

  it("lib_b52_b53_the_result_counts_groups_names_the_issues_and_says_how_many_more", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    fake.setStatus(runFixture("done"), {
      ...counts(300, 300, 58, 2, 240),
      canUndo: true,
      issues: [
        { groupKey: "demo|DEMO-011", name: "DEMO-011", outcome: "failed", reason: "failed" },
        { groupKey: "demo|DEMO-012", name: "DEMO-012", outcome: "skipped", reason: "changed" },
      ],
      issuesTotal: 242,
    });
    await finishWith(fake, getModel, progressEvent("done", 300, 300, { seq: 2, moved: 58, failed: 2, skipped: 240 }));
    const card = (await screen.findByText("已整理 58 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card).toHaveTextContent("DEMO-011整理失败");
    expect(card).toHaveTextContent("240 个已跳过");
    expect(card).toHaveTextContent("DEMO-012已改变");
    expect(card).toHaveTextContent("还有 240 个");
  });

  it("lib_b56_a_run_that_left_failures_shows_the_card_and_retry_takes_them_up_again", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    // The service ends such a run as stopped with the code `failed`, never as done.
    fake.setStatus(runFixture("stopped", "failed"), {
      ...counts(13, 13, 11, 2),
      canUndo: true,
      issues: [{ groupKey: "demo|DEMO-011", name: "DEMO-011", outcome: "failed", reason: "failed" }],
      issuesTotal: 1,
    });
    await finishWith(fake, getModel, progressEvent("stopped", 13, 13, { seq: 2, moved: 11, failed: 2, errorCode: "failed" }));
    const card = (await screen.findByText("已整理 11 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card).toHaveTextContent("DEMO-011整理失败");
    expect(within(card).getByRole("button", { name: "撤销" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "整理未全部完成" })).toBeInTheDocument();
    fireEvent.click(within(card).getByRole("button", { name: "重试" }));
    // UX-01: the card goes and the run stands before the service answers.
    expect(document.querySelector(".mp-batch-result")).toBeNull();
    expect(screen.getByRole("button", { name: "正在整理" })).toBeInTheDocument();
    await waitFor(() => expect(fake.port.organizeResume).toHaveBeenCalledTimes(1));
  });

  it("spc_b04_a_full_drive_stops_the_run_with_the_shared_notice", async () => {
    const fake = makePort({ status: statusFixture(runFixture("stopped", "drive_space_full"), { ...counts(13, 4, 4), canUndo: true }) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(await screen.findByRole("button", { name: "整理已停止" }));
    const popover = await screen.findByRole("dialog", { name: "整理进度" });
    expect(popover).toHaveTextContent("云盘空间不足，9 个番号未整理");
  });

  it("lib_b56_a_run_the_user_stopped_shows_no_result_card", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    fake.setStatus(runFixture("stopped", "stopped"), { ...counts(13, 4, 4), canUndo: true });
    await finishWith(fake, getModel, progressEvent("stopped", 13, 4, { seq: 2, moved: 4, errorCode: "stopped" }));
    expect(await screen.findByRole("button", { name: "整理已停止" })).toBeInTheDocument();
    expect(document.querySelector(".mp-batch-result")).toBeNull();
  });

  it("lib_b52_the_counts_stand_above_the_groups_when_nothing_failed", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    fake.setStatus(runFixture("done"), {
      ...counts(60, 60, 58, 0, 2),
      canUndo: true,
      issues: [
        { groupKey: "demo|DEMO-011", name: "DEMO-011", outcome: "skipped", reason: "changed" },
        { groupKey: "demo|DEMO-012", name: "DEMO-012", outcome: "skipped", reason: "changed" },
      ],
      issuesTotal: 2,
    });
    await finishWith(fake, getModel, progressEvent("done", 60, 60, { seq: 2, moved: 58, failed: 0, skipped: 2 }));
    const card = (await screen.findByText("已整理 58 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card).toHaveTextContent("2 个已跳过");
    expect(within(card).getAllByRole("heading")).toHaveLength(2);
  });

  it("lib_b53_a_failed_status_read_still_shows_the_result_with_the_numbers_of_the_event", async () => {
    const fake = makePort();
    const getModel = await openPlan(fake);
    vi.mocked(fake.port.organizeStatus).mockRejectedValue(new Error("read"));
    await finishWith(fake, getModel, progressEvent("done", 9, 9, { seq: 2, moved: 7, failed: 1, skipped: 1 }));
    const card = (await screen.findByText("已整理 7 个番号，2 个没有完成")).closest<HTMLElement>(".mp-batch-result")!;
    expect(card.querySelectorAll("li")).toHaveLength(0);
    expect(within(card).getByRole("button", { name: "撤销" })).toBeInTheDocument();
  });

  it("lib_b53_a_failed_status_read_after_an_undo_still_shows_the_result", async () => {
    const fake = makePort({ status: statusFixture(runFixture("done"), { ...counts(2, 2, 2), canUndo: true }) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "撤销上次整理" }));
    await waitFor(() => expect(fake.port.organizeUndo).toHaveBeenCalled());
    vi.mocked(fake.port.organizeStatus).mockRejectedValue(new Error("read"));
    fake.emit(progressEvent("undone", 2, 2, { seq: 1, moved: 0 }));
    expect(await screen.findByText("已撤销 2 个番号")).toBeInTheDocument();
  });

  const refusal = (code: string) => ({ code, messageKey: "ipc.request_conflict", retry: "none" });
  const refusals = [
    ["undo_unfinished", "上次撤销还没做完，请先继续撤销"],
    ["request_conflict", "已有整理在进行"],
    ["destination_missing", "目标文件夹已不存在"],
    ["ipc_failed", "整理请求未完成，请重试"],
    ["unknown_future_code", null],
  ] as const;

  it.each(refusals)("lib_b47_a_refused_start_names_its_reason_%s", async (code, reason) => {
    const fake = makePort({ start: (async () => { throw refusal(code); }) as LibraryPort["organizeStart"] });
    const getModel = await openPlan(fake);
    await act(async () => { await getModel().start(); });
    expect(screen.getByText(reason ?? "开始整理失败，请重试")).toBeInTheDocument();
  });

  it.each(refusals)("lib_b47_a_refused_continue_names_its_reason_%s", async (code, reason) => {
    const fake = makePort({ status: statusFixture(runFixture("stopped", "stopped"), counts(2, 1, 1)) });
    vi.mocked(fake.port.organizeResume).mockRejectedValue(refusal(code));
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "继续整理" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(reason ?? "继续失败，请重试");
  });

  it.each(refusals)("lib_b47_a_refused_undo_names_its_reason_%s", async (code, reason) => {
    const fake = makePort({ status: statusFixture(runFixture("done"), { ...counts(2, 2, 2), canUndo: true }) });
    vi.mocked(fake.port.organizeUndo).mockRejectedValue(refusal(code));
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(screen.getByTestId("menu-anchor"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "撤销上次整理" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(reason ?? "撤销失败，请重试");
  });

  it.each([
    ["interrupted", "上次整理被中断"],
    ["undo_unfinished", "上次撤销还没做完，请先继续撤销"],
  ])("lib_b47_the_stopped_run_says_%s_as_ruled", async (code, sentence) => {
    const fake = makePort({ status: statusFixture(runFixture("stopped", code), counts(2, 1, 1)) });
    render(<Host fake={fake} listDirectory={makeListDirectory()} />);
    fireEvent.click(await screen.findByRole("button", { name: "整理已停止" }));
    expect(await screen.findByRole("dialog", { name: "整理进度" })).toHaveTextContent(sentence);
  });

  it("lib_b37_the_rows_are_listitems_of_the_list", async () => {
    const fake = makePort();
    await openPlan(fake);
    const list = screen.getByRole("list", { name: "整理文件夹" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(3);
    fireEvent.click(screen.getByRole("button", { name: "不处理 4" }));
    for (const node of list.querySelectorAll(".mp-organize-row, .mp-organize-heading")) {
      expect(node.closest('[role="listitem"]')).not.toBeNull();
    }
  });

  it("lib_b54_450_rows_over_three_pages_keep_every_tick", async () => {
    const service = syntheticOrganize((sessionId) => sessionId, { organizeGroups: 442 });
    const fake = makePort();
    fake.port.organizePlan = vi.fn(service.organizePlan);
    fake.port.organizePlanPage = vi.fn(service.organizePlanPage);
    // 442 numbers and the one that only moves; 7 rows stay unticked.
    const getModel = await openPlan(fake, makeListDirectory(), 443);
    await waitFor(() => expect(getModel().rows).toHaveLength(450));
    expect(fake.port.organizePlanPage).toHaveBeenCalledTimes(2);
    for (const call of vi.mocked(fake.port.organizePlanPage).mock.calls) expect(call[0].limit).toBe(ORGANIZE_PLAN_PAGE_LIMIT);
    const expected = getModel().rows.filter((row) => row.ticked).map((row) => row.rowId);
    expect([...getModel().ticks].sort()).toEqual(expected.sort());
  });

  it("lib_b54_the_preview_refuses_a_page_of_201", async () => {
    const service = syntheticOrganize((sessionId) => sessionId, { organizeGroups: 442 });
    const plan = await service.organizePlan({ expectedSessionId: SESSION, folderIds: ["a"], destinationId: "a", allTogether: true });
    const page = { expectedSessionId: SESSION, planId: plan.planId, cursor: plan.nextCursor };
    await expect(service.organizePlanPage({ ...page, limit: 201 })).rejects.toMatchObject({ code: "invalid_input" });
    await expect(service.organizePlanPage({ ...page, limit: 200 })).resolves.toMatchObject({ nextCursor: "400" });
  });

  it("lib_b52_the_preview_counts_numbers_not_files", async () => {
    vi.useFakeTimers();
    try {
      const service = syntheticOrganize((sessionId) => sessionId, { organizeStepDelayMs: 1 });
      const plan = await service.organizePlan({ expectedSessionId: SESSION, folderIds: ["a"], destinationId: "a", allTogether: true });
      // DEMO-002 is two videos and one set folder: three files, one number.
      await service.organizeStart({ expectedSessionId: SESSION, planId: plan.planId, selectedRowIds: ["demo|DEMO-002"] });
      await vi.runAllTimersAsync();
      const done = await service.organizeStatus({ expectedSessionId: SESSION });
      expect(done.counts).toEqual({ total: 1, done: 1, moved: 1, skipped: 0, failed: 0 });
      await service.organizeUndo({ expectedSessionId: SESSION });
      await vi.runAllTimersAsync();
      const undone = await service.organizeStatus({ expectedSessionId: SESSION });
      expect(undone.counts).toEqual({ total: 1, done: 1, moved: 0, skipped: 0, failed: 0 });
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("row title", () => {
  const titled = (number: string, folder: string) => organizeRowTitle({
    ...fixtureRows()[0]!, key: { family: "demo", number }, targetFolderName: folder,
  });

  it("shows the number once, also when the folder name begins with it", () => {
    expect(titled("DEMO-001", "DEMO-001.示例作品.女優")).toBe("DEMO-001 · 示例作品.女優");
    expect(titled("n0501", "N0501 示例作品")).toBe("n0501 · 示例作品");
    expect(titled("DEMO-001", "DEMO-001")).toBe("DEMO-001");
  });

  it("keeps a name whose own number is longer or stands elsewhere", () => {
    expect(titled("n050", "n0501.示例作品")).toBe("n050 · n0501.示例作品");
    expect(titled("DEMO-001", "(示例)(DEMO-001)示例作品")).toBe("DEMO-001 · (示例)(DEMO-001)示例作品");
  });
});
