import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { CloudCreateDialog } from "../../src/features/cloud-downloads";
import type {
  CloudAdmissionItem,
  CloudPort,
  LineCheck,
} from "../../src/features/cloud-downloads";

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

function renderDialog(port: CloudPort, canReconcile = true) {
  const onCreated = vi.fn();
  const onOpenTasks = vi.fn();
  const onTargetChange = vi.fn();
  const view = render(
    <CloudCreateDialog
      sessionId={sessionId}
      port={port}
      target={{ id: "folder-1", name: "下载目录" }}
      canReconcile={canReconcile}
      onClose={vi.fn()}
      onCreated={onCreated}
      onOpenTasks={onOpenTasks}
      onTargetChange={onTargetChange}
      onSessionChanged={vi.fn()}
    />,
  );
  return { view, onCreated, onOpenTasks, onTargetChange };
}

function typeLines(text: string) {
  fireEvent.change(screen.getByRole("textbox", { name: "下载链接" }), { target: { value: text } });
}

it("UX-10 starts with a three-row textarea and a disabled empty-submit action", () => {
  renderDialog(fakeCloud());
  expect(screen.getByRole("textbox", { name: "下载链接" })).toHaveAttribute("rows", "3");
  expect(screen.getByRole("button", { name: "添加任务" })).toBeDisabled();
});

it("cld_link_1c_dialog_lists_supported_types", () => {
  renderDialog(fakeCloud());
  expect(screen.getByRole("textbox", { name: "下载链接" })).toHaveAttribute(
    "placeholder",
    "每行一个 http(s)、ftp、thunder、ed2k 或 magnet: 链接",
  );
  expect(screen.getByText("支持：磁力链接、HTTP/HTTPS、FTP、迅雷链接（thunder://）、电驴链接（ed2k://），以及 .torrent 种子文件")).toBeVisible();
});

const checks = (...items: LineCheck[]): LineCheck[] => items;
const check = (index: number, status: LineCheck["status"], kind: LineCheck["kind"] = null): LineCheck => ({
  index, status, kind, displayHint: "", sizeBytes: null,
});

it("prechecks each line, keeps rejected rows and submits only submittable lines", async () => {
  const admitted: CloudAdmissionItem[] = [];
  const createTasks = vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => {
    admitted.push(
      { index: 0, operationId: input.lines[0]!.operationId, taskId: "task-1", errorCode: null, outcome: "confirmed" },
      { index: 3, operationId: input.lines[1]!.operationId, taskId: null, errorCode: "cloud_input_invalid", outcome: "failed" },
    );
    return Promise.resolve(admitted);
  });
  const precheck = vi.fn().mockResolvedValue(checks(
    check(0, "valid_url", "url"),
    check(1, "invalid_format"),
    check(2, "duplicate"),
    check(3, "valid_magnet", "magnet"),
  ));
  const port = fakeCloud({ precheck, createTasks });
  const { onCreated, onOpenTasks } = renderDialog(port);
  const user = userEvent.setup();
  typeLines("https://example.com/a\nftp://invalid\nhttps://example.com/a\nmagnet:?xt=urn:btih:abc");
  expect(await screen.findByText("已识别 2 个链接 · 重复 1 行 · 无效 1 行")).toBeVisible();
  await waitFor(() => expect(precheck).toHaveBeenLastCalledWith({
    expectedSessionId: sessionId,
    lines: [
      { index: 0, text: "https://example.com/a" },
      { index: 1, text: "ftp://invalid" },
      { index: 2, text: "https://example.com/a" },
      { index: 3, text: "magnet:?xt=urn:btih:abc" },
    ],
    torrents: [],
  }));
  const list = screen.getByRole("list", { name: "下载链接" });
  expect(within(list).getByText("格式不支持")).toBeVisible();
  expect(within(list).getByText("重复链接")).toBeVisible();
  const submit = screen.getByRole("button", { name: "添加 2 个任务" });
  await user.click(submit);
  await waitFor(() => expect(createTasks).toHaveBeenCalledTimes(1));
  const payload = createTasks.mock.calls[0]![0] as Parameters<CloudPort["createTasks"]>[0];
  expect(payload.targetFolderId).toBe("folder-1");
  expect(payload.lines.map((line) => line.kind)).toEqual(["url", "magnet"]);
  expect(payload.lines.every((line) => typeof line.operationId === "string" && line.operationId.length > 0)).toBe(true);
  const results = await screen.findByRole("region", { name: "提交结果" });
  expect(within(results).getByText(/已创建/)).toBeVisible();
  expect(within(results).getByText(/失败/)).toBeVisible();
  expect(onCreated).toHaveBeenCalledTimes(1);
  await user.click(screen.getByRole("button", { name: "查看云任务" }));
  // LC-59: only the tasks that exist decide which list opens.
  expect(onOpenTasks).toHaveBeenCalledExactlyOnceWith(["task-1"]);
  expect(screen.queryByText("重试")).toBeNull();
});

it("A6 keeps lost receipts as outcome_unknown and reconciles only by the original operationId", async () => {
  let submitted: Parameters<CloudPort["createTasks"]>[0] | null = null;
  const createTasks = vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => {
    submitted = input;
    return Promise.resolve([{
      index: 0,
      operationId: input.lines[0]!.operationId,
      taskId: null,
      errorCode: "outcome_unknown",
      outcome: "outcome_unknown",
    }] satisfies CloudAdmissionItem[]);
  });
  const reconcileSubmission = vi.fn().mockImplementation((input: { operationId: string }) => Promise.resolve({
    operationId: input.operationId,
    outcome: "confirmed",
    taskId: "task-9",
  }));
  const port = fakeCloud({
    precheck: vi.fn().mockResolvedValue(checks(check(0, "valid_magnet", "magnet"))),
    createTasks,
    reconcileSubmission,
  });
  const { onCreated, onOpenTasks } = renderDialog(port);
  const user = userEvent.setup();
  typeLines("magnet:?xt=urn:btih:lost");
  expect(await screen.findByText("已识别 1 个链接")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "添加 1 个任务" }));
  const results = await screen.findByRole("region", { name: "提交结果" });
  expect(within(results).getByText(/待核对/)).toBeVisible();
  expect(screen.getByText(/部分行结果未知，只能按原提交核对；不会自动重新提交。/)).toBeVisible();
  expect(screen.queryByRole("button", { name: /重新提交|重试/ })).toBeNull();
  const original = submitted!.lines[0]!.operationId;
  await user.click(within(results).getByRole("button", { name: "核对状态" }));
  await waitFor(() => expect(reconcileSubmission).toHaveBeenCalledExactlyOnceWith({
    expectedSessionId: sessionId,
    operationId: original,
  }));
  expect(await within(results).findByText("已核对，任务已创建。")).toBeVisible();
  expect(within(results).getByText("已创建", { exact: true })).toBeVisible();
  expect(within(results).queryByText(/提交结果待核对。/)).toBeNull();
  expect(createTasks).toHaveBeenCalledTimes(1);
  expect(onCreated).toHaveBeenCalledTimes(2);
  const viewTasks = screen.getByRole("button", { name: "查看云任务" });
  expect(viewTasks).toBeVisible();
  await user.click(viewTasks);
  expect(onOpenTasks).toHaveBeenCalledExactlyOnceWith(["task-9"], "active");
});

it("reads the clipboard only on demand and adds torrent grants through the native picker", async () => {
  const readClipboardMagnet = vi.fn()
    .mockResolvedValueOnce({ grantId: "clip-1", displayHint: "磁力链接 · 已从剪贴板读取" })
    .mockResolvedValue(null);
  const pickTorrent = vi.fn().mockResolvedValue({
    cancelled: false, grantId: "torrent-1", displayName: "示例种子.torrent",
  });
  const precheck = vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) =>
    Promise.resolve(input.torrents.map((torrent) => check(torrent.index, "torrent_path", "torrent"))));
  const createTasks = vi.fn().mockResolvedValue([]);
  const port = fakeCloud({ readClipboardMagnet, pickTorrent, precheck, createTasks });
  renderDialog(port);
  const user = userEvent.setup();
  expect(readClipboardMagnet).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "读取剪贴板磁力" }));
  const group = await screen.findByRole("group", { name: "检测到剪贴板中的磁力链接" });
  expect(readClipboardMagnet).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: sessionId });
  await user.click(within(group).getByRole("button", { name: "添加磁力链接" }));
  expect(screen.queryByRole("group", { name: "检测到剪贴板中的磁力链接" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "读取剪贴板磁力" }));
  expect(await screen.findByText("剪贴板中没有磁力链接。")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "打开种子文件" }));
  expect(await screen.findByText("示例种子.torrent")).toBeVisible();
  await waitFor(() => expect(precheck).toHaveBeenLastCalledWith({
    expectedSessionId: sessionId,
    lines: [],
    torrents: [{ index: 1, grantId: "torrent-1" }],
  }));
  expect(await screen.findByText("已识别 2 个链接")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "添加 2 个任务" }));
  await waitFor(() => expect(createTasks).toHaveBeenCalledTimes(1));
  const payload = createTasks.mock.calls[0]![0] as Parameters<CloudPort["createTasks"]>[0];
  expect(payload.lines.map((line) => ({ kind: line.kind, grantId: line.grantId }))).toEqual([
    { kind: "magnet", grantId: "clip-1" },
    { kind: "torrent", grantId: "torrent-1" },
  ]);
});

it("LC-11 a recognised row says its kind once", async () => {
  const port = fakeCloud({
    readClipboardMagnet: vi.fn().mockResolvedValue({ grantId: "clip-1", displayHint: "示例影片" }),
    pickTorrent: vi.fn().mockResolvedValue({ cancelled: false, grantId: "torrent-1", displayName: "示例.torrent" }),
    precheck: vi.fn().mockImplementation((input: Parameters<CloudPort["precheck"]>[0]) => Promise.resolve([
      ...input.lines.map((line) => ({ ...check(line.index, "valid_magnet", "magnet"), displayHint: "磁力链接" })),
      ...input.torrents.map((torrent) => check(torrent.index, "torrent_path", "torrent")),
    ])),
  });
  renderDialog(port);
  const user = userEvent.setup();
  typeLines("magnet:?xt=urn:btih:abc");
  await user.click(screen.getByRole("button", { name: "读取剪贴板磁力" }));
  await user.click(await screen.findByRole("button", { name: "添加磁力链接" }));
  await user.click(screen.getByRole("button", { name: "打开种子文件" }));
  expect(await screen.findByText("已识别 3 个链接")).toBeVisible();
  const rows = within(screen.getByRole("list", { name: "下载链接" })).getAllByRole("listitem");
  expect(rows.map((row) => row.textContent)).toEqual([
    "magnet:?xt=urn:btih:abc磁力链接",
    "剪贴板磁力链接",
    "示例.torrent种子文件",
  ]);
});

it("LC-37 the result state keeps focus on the dialog panel so Esc closes it", async () => {
  const onClose = vi.fn();
  const port = fakeCloud({
    precheck: vi.fn().mockResolvedValue(checks(check(0, "valid_url", "url"))),
    createTasks: vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => Promise.resolve([{
      index: 0, operationId: input.lines[0]!.operationId, taskId: "task-1", errorCode: null, outcome: "confirmed",
    }] satisfies CloudAdmissionItem[])),
  });
  render(
    <CloudCreateDialog
      sessionId={sessionId} port={port} target={{ id: "folder-1", name: "下载目录" }} canReconcile
      onClose={onClose} onCreated={vi.fn()} onOpenTasks={vi.fn()} onTargetChange={vi.fn()} onSessionChanged={vi.fn()}
    />,
  );
  const user = userEvent.setup();
  typeLines("https://example.com/a.bin");
  expect(await screen.findByText("已识别 1 个链接")).toBeVisible();
  const submit = screen.getByRole("button", { name: "添加 1 个任务" });
  submit.focus();
  await user.click(submit);
  await screen.findByRole("region", { name: "提交结果" });
  const panel = screen.getByRole("dialog");
  await waitFor(() => expect(panel).toHaveFocus());
  fireEvent.keyDown(panel, { key: "Escape" });
  expect(onClose).toHaveBeenCalled();
});

it("LC-36 shows the torrent refusal sentences from the shared error table", async () => {
  const user = userEvent.setup();
  for (const [code, text] of [
    ["torrent_invalid", "无法读取这个种子文件，请换一个文件。"],
    ["torrent_too_large", "种子文件超过 10 MB。"],
  ] as const) {
    const port = fakeCloud({
      pickTorrent: vi.fn().mockRejectedValue({ code, messageKey: `cloud.${code}`, retry: "none" }),
    });
    const view = render(
      <CloudCreateDialog
        sessionId={sessionId} port={port} target={{ id: "folder-1", name: "下载目录" }} canReconcile
        onClose={vi.fn()} onCreated={vi.fn()} onOpenTasks={vi.fn()} onTargetChange={vi.fn()} onSessionChanged={vi.fn()}
      />,
    );
    await user.click(screen.getByRole("button", { name: "打开种子文件" }));
    expect(await screen.findByText(text)).toBeVisible();
    view.unmount();
  }
});

it("LC-11 the result of adding a link shows no task id", async () => {
  const port = fakeCloud({
    precheck: vi.fn().mockResolvedValue(checks(check(0, "valid_url", "url"))),
    createTasks: vi.fn().mockImplementation((input: Parameters<CloudPort["createTasks"]>[0]) => Promise.resolve([{
      index: 0, operationId: input.lines[0]!.operationId, taskId: "VOtask-9", errorCode: null, outcome: "confirmed",
    }] satisfies CloudAdmissionItem[])),
  });
  renderDialog(port);
  const user = userEvent.setup();
  typeLines("https://example.com/a.bin");
  expect(await screen.findByText("已识别 1 个链接")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "添加 1 个任务" }));
  const results = await screen.findByRole("region", { name: "提交结果" });
  expect(within(results).getByText("已创建", { exact: true })).toBeVisible();
  expect(results).not.toHaveTextContent("VOtask-9");
});
