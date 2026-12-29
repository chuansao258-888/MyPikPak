import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { expect, it, vi } from "vitest";
import { FeedbackProvider, SpaceNotice, SpaceNoticeContext } from "../../src/components";
import { useFeedbackState } from "../../src/components/feedback/FeedbackProvider";
import { useRunningSaves } from "../../src/app/hooks/useRunningSaves";
import { CloudCreateDialog, CloudTasksPage } from "../../src/features/cloud-downloads";
import type { CloudPage, CloudPort, CloudSnapshot, LineCheck } from "../../src/features/cloud-downloads";
import { zhCN } from "../../src/locales/zh-CN";
import { GIB, renderWithSpace } from "./spc-helpers";

const sessionId = "session-1";

function fakeCloud(overrides: Partial<CloudPort> = {}): CloudPort {
  return {
    pickTorrent: vi.fn().mockResolvedValue({ cancelled: true, grantId: null, displayName: null }),
    precheck: vi.fn().mockResolvedValue([]),
    createTasks: vi.fn().mockResolvedValue([]),
    reconcileSubmission: vi.fn().mockResolvedValue({ operationId: "op", outcome: "unknown", taskId: null }),
    listTasks: vi.fn().mockResolvedValue({ tasks: [], nextCursor: null, pending: [] }),
    subscribe: vi.fn(() => () => undefined),
    setPolling: vi.fn().mockResolvedValue({ enabled: true }),
    removeTask: vi.fn().mockResolvedValue(true),
    readClipboardMagnet: vi.fn().mockResolvedValue(null),
    ...overrides,
  };
}

const valid = (index: number, sizeBytes: number | null = null): LineCheck => ({
  index, status: "valid_url", kind: "url", displayHint: "example.com", sizeBytes,
});

function CloudCreateHost({
  port,
  onCreated,
  onTargetChange,
  onOpenTasks,
}: {
  port: CloudPort;
  onCreated: () => void;
  onTargetChange: () => void;
  onOpenTasks?: (taskIds: (string | null)[]) => void;
}) {
  const [open, setOpen] = useState(true);
  const feedback = useFeedbackState();
  const saves = useRunningSaves({
    sessionId,
    cloudPort: port,
    publishToast: () => 1,
    withdrawToast: vi.fn(),
    onOpenFolder: vi.fn(),
    onOpenCloudTasks: onOpenTasks ?? vi.fn(),
    onContentRevision: vi.fn(),
    onCloudCreated: () => onCreated(),
  });
  const active = saves.activeRecord;
  return (
    <>
      {active?.surface === "cloud-create" && active.linksInput && active.result?.kind === "links" ? (
        <CloudCreateDialog
          key={active.key}
          sessionId={sessionId}
          port={port}
          target={active.linksInput.target}
          canReconcile
          initialState={{ lines: active.linksInput.lines, items: active.result.items }}
          onSubmitLinks={(input) => {
            saves.closeActiveRecord();
            saves.startLinksSave({ surface: "cloud-create", target: input.target, lines: input.lines });
          }}
          onClose={saves.closeActiveRecord}
          onCreated={onCreated}
          onTargetChange={onTargetChange}
          onSessionChanged={vi.fn()}
        />
      ) : open ? (
        <CloudCreateDialog
          sessionId={sessionId}
          port={port}
          target={{ id: "folder-1", name: "下载目录" }}
          canReconcile
          onSubmitLinks={(input) => {
            setOpen(false);
            saves.startLinksSave({ surface: "cloud-create", target: input.target, lines: input.lines });
          }}
          onClose={() => setOpen(false)}
          onCreated={onCreated}
          onTargetChange={onTargetChange}
          onSessionChanged={vi.fn()}
        />
      ) : null}
      {feedback.inlineItems.map((item) => (
        <button key={item.id} type="button" onClick={item.action?.onClick}>
          {item.message} · {item.action?.label}
        </button>
      ))}
    </>
  );
}

function renderDialog(port: CloudPort, overrides: Parameters<typeof renderWithSpace>[1] = {}) {
  const onTargetChange = vi.fn();
  const onCreated = vi.fn();
  const view = renderWithSpace(
    <FeedbackProvider defaultRegion="app" dismissLabel="关闭">
      <CloudCreateHost port={port} onCreated={onCreated} onTargetChange={onTargetChange} />
    </FeedbackProvider>,
    overrides,
  );
  return { ...view, onTargetChange, onCreated };
}

async function openRestoredRecord() {
  const notice = await screen.findByRole("button", { name: /查看$/ });
  fireEvent.click(notice);
}

function typeLines(text: string) {
  fireEvent.change(screen.getByRole("textbox", { name: "下载链接" }), { target: { value: text } });
}

function refusingPort() {
  const precheck = vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) =>
    Promise.resolve(input.lines.map((line) => valid(line.index))));
  const createTasks = vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => {
    const [first, second] = input.lines;
    return Promise.resolve([
      { index: first!.index, operationId: first!.operationId, taskId: "task-1", errorCode: null, outcome: "confirmed" as const },
      { index: second!.index, operationId: second!.operationId, taskId: null, errorCode: "drive_space_full", outcome: "failed" as const },
    ]);
  });
  return fakeCloud({ precheck, createTasks });
}

it("spc_b04_cloud_download_dialog_keeps_unsent_links_and_opens_quota", async () => {
  const port = refusingPort();
  const { openQuota, onTargetChange } = renderDialog(port);
  typeLines("https://example.com/ok\nhttps://example.com/full");
  await screen.findByText("已识别 2 个链接");
  fireEvent.click(screen.getByRole("button", { name: "添加 2 个任务" }));
  await openRestoredRecord();
  expect(await screen.findByText("云盘空间不足，已提交 1 个，1 个未提交")).toBeVisible();
  expect(screen.getByRole("textbox", { name: "下载链接" })).toHaveValue("https://example.com/full");
  expect(onTargetChange).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b04_cloud_failed_task_row_shows_the_space_notice_and_retry", async () => {
  const failed = {
    taskId: "cloud-fail", kind: "url" as const, state: "failed" as const, fileName: "失败.bin",
    sizeBytes: 1024, progressPermille: 0, errorCode: "drive_space_full",
  };
  const page: CloudPage = { tasks: [failed], nextCursor: null, pending: [] };
  const snapshot: CloudSnapshot = {
    sessionId, revision: 1, polling: true, unavailable: false, active: [], unresolved: [],
    completedCount: 0, failedCount: 1, transferredBytes: 0, totalBytes: 0,
  };
  const port = fakeCloud({ listTasks: vi.fn().mockResolvedValue(page) });
  const { openQuota } = renderWithSpace(
    <CloudTasksPage
      sessionId={sessionId}
      port={port}
      snapshot={snapshot}
      snapshotError={null}
      canCreate
      canRemove
      canReconcile
      initialFilter="failed"
      refreshToken={0}
      onNewTask={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  expect(await screen.findByText("云盘空间不足")).toBeVisible();
  expect(screen.getByRole("button", { name: "重新提交" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b05_cloud_dialog_shows_one_shortfall_line_when_the_size_is_known", async () => {
  const precheck = vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) =>
    Promise.resolve(input.lines.map((line) => valid(line.index, line.text.includes("ed2k") ? 70 * GIB : null))));
  renderDialog(fakeCloud({ precheck }));
  typeLines("ed2k://|file|big.mkv|75161927680|0123456789abcdef0123456789abcdef|/");
  expect(await screen.findByText("云盘剩余 60.0 GB，可能放不下全部文件。")).toBeVisible();
  expect(screen.getByRole("button", { name: "添加 1 个任务" })).toBeEnabled();
  typeLines("https://example.com/small");
  await waitFor(() => expect(screen.queryByText(/可能放不下全部文件/)).toBeNull());
});

it("spc_b03_cloud_dialog_keeps_unsent_lines_and_surfaces_unknown_for_reconcile", async () => {
  const precheck = vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) =>
    Promise.resolve(input.lines.map((line) => line.text === "ftp://invalid"
      ? { index: line.index, status: "invalid_format" as const, kind: null, displayHint: "", sizeBytes: null }
      : valid(line.index))));
  let submitted: Parameters<CloudPort["createTasks"]>[0] | null = null;
  const reconcileSubmission = vi.fn().mockResolvedValue({
    operationId: "op-unknown", outcome: "confirmed", taskId: "task-9",
  });
  const createTasks = vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => {
    submitted = input;
    return Promise.resolve([
      { index: input.lines[0]!.index, operationId: input.lines[0]!.operationId, taskId: null, errorCode: "outcome_unknown", outcome: "outcome_unknown" as const },
      { index: input.lines[1]!.index, operationId: input.lines[1]!.operationId, taskId: null, errorCode: "drive_space_full", outcome: "failed" as const },
    ]);
  });
  const port = fakeCloud({ precheck, createTasks, reconcileSubmission });
  renderDialog(port);
  typeLines("https://example.com/unknown\nhttps://example.com/full\nhttps://example.com/unsent\nftp://invalid");
  await screen.findByText(/已识别 3 个链接/);
  fireEvent.click(screen.getByRole("button", { name: "添加 3 个任务" }));
  await openRestoredRecord();
  expect(await screen.findByText("云盘空间不足，已提交 0 个，2 个未提交")).toBeVisible();
  expect(screen.getByRole("textbox", { name: "下载链接" }))
    .toHaveValue("https://example.com/full\nhttps://example.com/unsent");
  const results = await screen.findByRole("region", { name: "提交结果" });
  expect(within(results).getByText(/待核对/)).toBeVisible();
  const original = submitted!.lines[0]!.operationId;
  fireEvent.click(within(results).getByRole("button", { name: "核对状态" }));
  await waitFor(() => expect(reconcileSubmission).toHaveBeenCalledWith({
    expectedSessionId: sessionId, operationId: original,
  }));
  expect(await within(results).findByText("已核对，任务已创建。")).toBeVisible();
});

it("spc_b06_cloud_failed_row_does_not_reread_space", async () => {
  const failed = {
    taskId: "cloud-fail", kind: "url" as const, state: "failed" as const, fileName: "失败.bin",
    sizeBytes: 1024, progressPermille: 0, errorCode: "drive_space_full",
  };
  const page: CloudPage = { tasks: [failed], nextCursor: null, pending: [] };
  const snapshot: CloudSnapshot = {
    sessionId, revision: 1, polling: true, unavailable: false, active: [], unresolved: [],
    completedCount: 0, failedCount: 1, transferredBytes: 0, totalBytes: 0,
  };
  const port = fakeCloud({ listTasks: vi.fn().mockResolvedValue(page) });
  const { refreshSpace } = renderWithSpace(
    <CloudTasksPage
      sessionId={sessionId}
      port={port}
      snapshot={snapshot}
      snapshotError={null}
      canCreate
      canRemove
      canReconcile
      initialFilter="failed"
      refreshToken={0}
      onNewTask={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  expect(await screen.findByText("云盘空间不足")).toBeVisible();
  expect(refreshSpace).not.toHaveBeenCalled();
});

it("spc_b06_space_notice_reads_once_while_the_numbers_change", () => {
  const refreshSpace = vi.fn();
  const view = (usedBytes: number) => (
    <SpaceNoticeContext.Provider value={{ openQuota: vi.fn(), refreshSpace, shortfall: () => null }}>
      <SpaceNotice code="drive_space_full" labels={zhCN.driveSpace} />
      <span>{usedBytes}</span>
    </SpaceNoticeContext.Provider>
  );
  const { rerender } = render(view(1));
  expect(refreshSpace).toHaveBeenCalledTimes(1);
  rerender(view(2));
  rerender(view(3));
  expect(refreshSpace).toHaveBeenCalledTimes(1);
});

it("spc_b06_cloud_dialog_rereads_space_once_after_a_refusal", async () => {
  const port = refusingPort();
  const { refreshSpace } = renderDialog(port);
  typeLines("https://example.com/ok\nhttps://example.com/full");
  await screen.findByText("已识别 2 个链接");
  fireEvent.click(screen.getByRole("button", { name: "添加 2 个任务" }));
  await openRestoredRecord();
  await screen.findByText("云盘空间不足，已提交 1 个，1 个未提交");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
});

it("spc2_1_cloud_dialog_drops_a_duplicate_of_a_settled_line", async () => {
  const precheck = vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) =>
    Promise.resolve(input.lines.map((line, position) => ({
      ...valid(line.index),
      status: input.lines.length === 3 && position === 1 ? "duplicate" as const : "valid_url" as const,
    }))));
  const createTasks = vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => Promise.resolve([
    { index: input.lines[0]!.index, operationId: input.lines[0]!.operationId, taskId: "task-1", errorCode: null, outcome: "confirmed" as const },
    { index: input.lines[1]!.index, operationId: input.lines[1]!.operationId, taskId: null, errorCode: "drive_space_full", outcome: "failed" as const },
  ]));
  renderDialog(fakeCloud({ precheck, createTasks }));
  typeLines("https://example.com/a\nhttps://example.com/a\nhttps://example.com/b");
  await screen.findByText(/已识别 2 个链接/);
  fireEvent.click(screen.getByRole("button", { name: "添加 2 个任务" }));
  await openRestoredRecord();
  expect(await screen.findByText("云盘空间不足，已提交 1 个，1 个未提交")).toBeVisible();
  expect(screen.getByRole("textbox", { name: "下载链接" })).toHaveValue("https://example.com/b");
});

it("spc2_2_cloud_dialog_keeps_unknown_results_across_a_new_submit", async () => {
  const precheck = vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) =>
    Promise.resolve(input.lines.map((line) => valid(line.index))));
  const createTasks = vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => {
    if (createTasks.mock.calls.length === 1) {
      return Promise.resolve([
        { index: input.lines[0]!.index, operationId: input.lines[0]!.operationId, taskId: null, errorCode: "outcome_unknown", outcome: "outcome_unknown" as const },
        { index: input.lines[1]!.index, operationId: input.lines[1]!.operationId, taskId: null, errorCode: "drive_space_full", outcome: "failed" as const },
      ]);
    }
    return Promise.resolve(input.lines.map((line) => ({
      index: line.index, operationId: line.operationId, taskId: `task-${line.index}`, errorCode: null, outcome: "confirmed" as const,
    })));
  });
  const reconcileSubmission = vi.fn().mockResolvedValue({
    operationId: "op-unknown", outcome: "confirmed", taskId: "task-9",
  });
  const port = fakeCloud({ precheck, createTasks, reconcileSubmission });
  renderDialog(port);
  typeLines("https://example.com/unknown\nhttps://example.com/full\nhttps://example.com/unsent");
  await screen.findByText(/已识别 3 个链接/);
  fireEvent.click(screen.getByRole("button", { name: "添加 3 个任务" }));
  await openRestoredRecord();
  expect(await screen.findByText("云盘空间不足，已提交 0 个，2 个未提交")).toBeVisible();
  const original = createTasks.mock.calls[0]![0].lines[0]!.operationId;
  const results = await screen.findByRole("region", { name: "提交结果" });
  expect(within(results).getByText("https://example.com/unknown")).toBeVisible();
  fireEvent.click(within(results).getByRole("button", { name: "核对状态" }));
  await waitFor(() => expect(reconcileSubmission).toHaveBeenCalledWith({
    expectedSessionId: sessionId, operationId: original,
  }));
  await waitFor(() => expect(precheck).toHaveBeenCalledTimes(2));
  const again = await screen.findByRole("button", { name: "添加 2 个任务" });
  await waitFor(() => expect(again).toBeEnabled());
  fireEvent.click(again);
  await waitFor(() => expect(createTasks).toHaveBeenCalledTimes(2));
});

it("spc2_3_cloud_dialog_labels_an_unknown_result_with_its_own_link", async () => {
  const precheck = vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) =>
    Promise.resolve(input.lines.map((line) => valid(line.index))));
  const createTasks = vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => Promise.resolve([
    { index: input.lines[0]!.index, operationId: input.lines[0]!.operationId, taskId: null, errorCode: "outcome_unknown", outcome: "outcome_unknown" as const },
    { index: input.lines[1]!.index, operationId: input.lines[1]!.operationId, taskId: null, errorCode: "drive_space_full", outcome: "failed" as const },
  ]));
  renderDialog(fakeCloud({ precheck, createTasks }));
  typeLines("https://example.com/unknown\nhttps://example.com/full");
  await screen.findByText(/已识别 2 个链接/);
  fireEvent.click(screen.getByRole("button", { name: "添加 2 个任务" }));
  await openRestoredRecord();
  expect(await screen.findByText("云盘空间不足，已提交 0 个，1 个未提交")).toBeVisible();
  expect(screen.getByRole("textbox", { name: "下载链接" })).toHaveValue("https://example.com/full");
  const results = await screen.findByRole("region", { name: "提交结果" });
  const unknownRow = within(results).getByText("https://example.com/unknown").closest("li")!;
  const failedRow = within(results).getByText("https://example.com/full").closest("li")!;
  expect(unknownRow).toHaveAttribute("data-outcome", "outcome_unknown");
  expect(within(unknownRow).getByText(/待核对/)).toBeVisible();
  expect(failedRow).toHaveAttribute("data-outcome", "failed");
  expect(within(failedRow).queryByText(/待核对/)).toBeNull();
});
