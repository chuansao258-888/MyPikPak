import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, it, vi } from "vitest";
import type { AppProps } from "../../src/app";
import { useTransferSegment } from "../../src/app/hooks/useTransferSegment";
import type { AppRoute } from "../../src/app/routes";
import { areWorkspacePagesPropsEqual } from "../../src/app/WorkspacePages/compare";
import { ContentErrorBoundary } from "../../src/app/WorkspacePages/ContentErrorBoundary";
import { PageShell } from "../../src/app/WorkspacePages/pageShells";
import type { WorkspacePagesProps } from "../../src/app/WorkspacePages/props";
import { PageHeader, TaskSummaryCard } from "../../src/components";
import { TransferSegments, TransfersPage } from "../../src/features/transfers";
import type { UploadPort } from "../../src/features/uploads";
import { queuePort, renderApp, tasksFor, waitForFiles } from "./stage-i-behavior-helpers";

const ALL = { hasTransfers: true, canUpload: true, hasCloud: true, hasLibrary: true };

function segmentHook(ways: typeof ALL = ALL) {
  return renderHook(({ sessionId, ...usable }: { sessionId: string } & typeof ALL) => {
    const [activePage, setActivePage] = useState<AppRoute>("files");
    return { activePage, setActivePage, ...useTransferSegment({ sessionId, activePage, setActivePage, ...usable }) };
  }, { initialProps: { sessionId: "session-1", ...ways } });
}

const cloudPort = () => ({
  subscribe: vi.fn(() => () => undefined),
  listTasks: vi.fn().mockResolvedValue({ tasks: [], nextCursor: null, pending: [] }),
  pickTorrent: vi.fn(), precheck: vi.fn(), createTasks: vi.fn(), reconcileSubmission: vi.fn(),
  setPolling: vi.fn(), removeTask: vi.fn(), readClipboardMagnet: vi.fn(),
}) as unknown as NonNullable<AppProps["cloudPort"]>;

const control = () => screen.getByRole("group", { name: "传输队列" });
const pressed = () => within(control()).getAllByRole("button").filter((button) => button.getAttribute("aria-pressed") === "true")
  .map((button) => button.textContent);
const filter = (name: RegExp) => screen.getByRole("button", { name });

async function openTransfers() {
  renderApp({ transferPort: queuePort(tasksFor("completed")), cloudPort: cloudPort(), uploadPort: {} as UploadPort });
  await waitForFiles();
  const user = userEvent.setup();
  const toTransfers = () => user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /^传输/ }));
  await toTransfers();
  await waitFor(() => expect(screen.getByRole("heading", { name: "传输" })).toHaveFocus());
  return { user, toTransfers };
}

it("sct_1_only_usable_segments_show_and_scrape_waits_for_its_page", () => {
  expect(segmentHook().result.current.available).toEqual(["download", "upload", "cloud"]);
  const cloudOnly = segmentHook({ hasTransfers: false, canUpload: false, hasCloud: true, hasLibrary: true });
  expect(cloudOnly.result.current.available).toEqual(["cloud"]);
  expect(cloudOnly.result.current.segment).toBe("cloud");
  const none = segmentHook({ hasTransfers: false, canUpload: false, hasCloud: false, hasLibrary: false });
  act(() => none.result.current.openSegment("cloud"));
  expect(none.result.current.activePage).toBe("files");
});

it("sct_1_an_entry_that_names_a_filter_wins_and_each_segment_keeps_its_own", () => {
  const { result } = segmentHook();
  act(() => result.current.openSegment("upload", "failed"));
  expect(result.current).toMatchObject({ activePage: "transfers", segment: "upload", filters: { upload: "failed" }, epoch: 1 });
  act(() => result.current.keepFilter("upload", "completed"));
  act(() => result.current.changeSegment("cloud"));
  act(() => result.current.keepFilter("cloud", "failed"));
  act(() => result.current.setActivePage("files"));
  act(() => result.current.openSegment());
  expect(result.current).toMatchObject({ activePage: "transfers", segment: "cloud", filters: { upload: "completed", cloud: "failed" }, epoch: 1 });
  act(() => result.current.openSegment("cloud", "active"));
  expect(result.current.filters).toEqual({ upload: "completed", cloud: "active" });
});

it("sct_1_a_confirmed_upload_picks_the_segment_without_leaving_the_page", () => {
  const { result } = segmentHook();
  act(() => result.current.showSegment("upload", "all"));
  expect(result.current).toMatchObject({ activePage: "files", segment: "upload", filters: { upload: "all" } });
});

it("sct_1_a_segment_this_account_cannot_use_leads_to_the_last_and_a_new_session_starts_anew", () => {
  const { result, rerender } = segmentHook({ ...ALL, canUpload: false });
  act(() => result.current.openSegment("cloud", "failed"));
  act(() => result.current.openSegment("upload", "active"));
  expect(result.current).toMatchObject({ activePage: "transfers", segment: "cloud", filters: { cloud: "failed" } });
  rerender({ sessionId: "session-2", ...ALL });
  expect(result.current).toMatchObject({ segment: "download", filters: {}, epoch: 0 });
});

it("sct_9_a_new_session_puts_the_focus_on_the_title", () => {
  const page = document.createElement("main");
  page.innerHTML = '<h1 tabindex="-1">传输</h1><div class="mp-transfer-scope"><button aria-pressed="true">云下载</button></div>';
  document.body.append(page);
  const { result, rerender } = segmentHook();
  act(() => result.current.openSegment());
  act(() => result.current.changeSegment("cloud"));
  result.current.onPageReady(page);
  expect(page.querySelector("button")).toHaveFocus();
  rerender({ sessionId: "session-2", ...ALL });
  result.current.onPageReady(page);
  expect(page.querySelector("h1")).toHaveFocus();
  page.remove();
});

it("sct_1_the_progress_of_a_folder_reaches_the_page", () => {
  const props = (segment: string, transfers: object) => ({
    activePage: "transfers", transferSegment: SEGMENTS[segment], transfers,
    collectionMemberships: {}, collectionQuickAdd: {}, batchRename: {}, filesNav: {}, upload: {}, cloud: {},
  }) as unknown as WorkspacePagesProps;
  const SEGMENTS: Record<string, object> = { upload: { segment: "upload" }, cloud: { segment: "cloud" } };
  for (const key of ["folderJobs", "uploadPace", "uploadFolderTotal"]) {
    expect(areWorkspacePagesPropsEqual(props("upload", {}), props("upload", { [key]: {} })), key).toBe(false);
    expect(areWorkspacePagesPropsEqual(props("cloud", {}), props("cloud", { [key]: {} })), key).toBe(true);
  }
});

it("sct_1_filters_stay_while_the_app_runs", async () => {
  const { user, toTransfers } = await openTransfers();
  await user.click(await screen.findByRole("button", { name: /^已完成/ }));
  await user.click(within(control()).getByRole("button", { name: "云下载" }));
  await user.click(await screen.findByRole("button", { name: /^失败/ }));
  await user.click(within(control()).getByRole("button", { name: "PC 下载" }));
  await waitFor(() => expect(filter(/^已完成/)).toHaveAttribute("aria-pressed", "true"));
  await user.click(within(control()).getByRole("button", { name: "云下载" }));
  await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /^全部文件/ }));
  await waitForFiles();
  await toTransfers();
  await waitFor(() => expect(pressed()).toEqual(["云下载"]));
  expect(filter(/^失败/)).toHaveAttribute("aria-pressed", "true");
});

it("sct_2_the_cloud_segment_is_传输_with_its_own_actions_and_the_sidebar_marks_传输", async () => {
  const { user } = await openTransfers();
  await user.click(within(control()).getByRole("button", { name: "云下载" }));
  expect(await screen.findByRole("group", { name: "云任务操作" })).toBeInTheDocument();
  expect(screen.getByRole("heading", { name: "传输" })).toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "云任务" })).toBeNull();
  expect(within(screen.getByRole("navigation")).getByRole("button", { name: /^传输/ })).toHaveAttribute("aria-current", "page");
  expect(control().closest(".mp-page-header-trailing--start")).not.toBeNull();
});

it("sct_9_the_control_keeps_the_focus_and_every_other_way_in_goes_to_the_title", async () => {
  const { user, toTransfers } = await openTransfers();
  for (const name of ["云下载", "本地上传", "PC 下载"]) {
    await user.click(within(control()).getByRole("button", { name }));
    await waitFor(() => expect(pressed()).toEqual([name]));
    await waitFor(() => expect(within(control()).getByRole("button", { name })).toHaveFocus());
  }
  await user.click(within(screen.getByRole("navigation")).getByRole("button", { name: /^全部文件/ }));
  await waitForFiles();
  await toTransfers();
  await waitFor(() => expect(screen.getByRole("heading", { name: "传输" })).toHaveFocus());
});

const segments = <TransferSegments segments={["download", "cloud"]} value="cloud" onChange={vi.fn()} />;

it("sct_9_the_loading_page_and_a_failed_page_show_the_control", () => {
  const onPageReady = vi.fn();
  const shell = render(<PageShell title="传输" controls={segments} onPageReady={onPageReady} />);
  expect(pressed()).toEqual(["云下载"]);
  expect(onPageReady).toHaveBeenCalledExactlyOnceWith(expect.any(HTMLElement));
  shell.unmount();
  const silent = vi.spyOn(console, "error").mockImplementation(() => undefined);
  const Broken = () => { throw new Error("broken"); };
  render(<ContentErrorBoundary header={<PageHeader title="传输" controls={segments} />}><Broken /></ContentErrorBoundary>);
  expect(pressed()).toEqual(["云下载"]);
  silent.mockRestore();
});

it("sct_9_the_page_actions_are_named_icons_only_in_a_narrow_row", async () => {
  const width = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect");
  const rect = (value: number) => ({ width: value, height: 0, top: 0, left: 0, right: value, bottom: 0, x: 0, y: 0, toJSON: () => ({}) });
  const show = async (value: number) => {
    width.mockReturnValue(rect(value));
    const view = render(<TransfersPage sessionId="session-1" transferPort={queuePort(tasksFor("running"))}
      segments={segments} onSessionChanged={vi.fn()} onBackToFiles={vi.fn()} />);
    const button = await screen.findByRole("button", { name: "全部暂停" });
    const looks = { icon: button.classList.contains("mp-icon-button"), resume: screen.getByRole("button", { name: "全部继续" }).classList.contains("mp-icon-button") };
    view.unmount();
    return looks;
  };
  expect(await show(1116)).toEqual({ icon: false, resume: false });
  expect(await show(888)).toEqual({ icon: true, resume: true });
  width.mockRestore();
});

it("sct_3_task_summary_card_shows_only_the_parts_it_is_given", () => {
  const onStop = vi.fn();
  const { rerender } = render(<TaskSummaryCard ariaLabel="摘要" title="12 / 40" meta="失败 1" progress={{ value: 0.3, label: "进度" }}
    actions={<button type="button" onClick={onStop}>停止</button>} />);
  const card = screen.getByRole("region", { name: "摘要" });
  expect(within(card).getByRole("progressbar", { name: "进度" })).toBeInTheDocument();
  expect(within(card).queryByRole("status")).toBeNull();
  fireEvent.click(within(card).getByRole("button", { name: "停止" }));
  expect(onStop).toHaveBeenCalledOnce();
  rerender(<TaskSummaryCard ariaLabel="摘要" note={{ tone: "warn", icon: "pause", text: "正在等待" }} />);
  expect(within(card).getByRole("status")).toHaveTextContent("正在等待");
  expect(within(card).queryByRole("progressbar")).toBeNull();
});
