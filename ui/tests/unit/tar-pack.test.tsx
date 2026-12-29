import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";

import type { TarPackResult, TarTaskSnapshot } from "../../src/domain/cloud";
import type { CloudPort, CloudSnapshot } from "../../src/features/cloud-downloads/state/types";
import { FilesPage, type DriveChangeEvent, type DriveEntry, type DrivePort } from "../../src/features/files";
import { TarPackDialog } from "../../src/features/files/dialogs/TarPackDialog";

const folder = (id: string, name: string): DriveEntry => ({ id, name, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false });
const file: DriveEntry = { id: "file", name: "报告.pdf", kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false };
// LC-5: only folders can be packed, so the shared fixture is a folder.
const entry = folder("one", "旅行照片");
const port: DrivePort = { listDirectory: async () => ({ items: [entry], nextCursor: null }) };
const SERVER_NAME_HINT = "文件夹会在原位置变成一个 .tar 文件，文件名由服务器决定。";

const accepted = (operationId: string): TarPackResult =>
  ({ operationId, state: "pending", replayed: false, errorCode: null, convertedIds: ["one"], stoppedId: null });
const task = (operationId: string, state: TarTaskSnapshot["state"], errorCode: string | null = null): TarTaskSnapshot =>
  ({ operationId, state, fileName: null, originLabel: null, errorCode });

/** Packs the one listed folder, from the row to the button of the dialog. */
async function packTheRow() {
  const row = await screen.findByRole("option", { name: /旅行照片/ });
  if (row.getAttribute("aria-selected") !== "true") fireEvent.click(row);
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  fireEvent.click(within(screen.getByRole("dialog", { name: "打包为 tar" })).getByRole("button", { name: "打包" }));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "打包为 tar" })).toBeNull());
}
const batchNotice = () => document.querySelector<HTMLElement>(".mp-batch-result");

const barAction = (name: string) => document.querySelector<HTMLElement>(".mp-selection-bar")!.querySelector(`button[aria-label="${name}"]`);

/** Selects the named rows and returns whether the bar and the context menu offer the action. */
async function offeredFor(names: string[]) {
  for (const [index, name] of names.entries()) {
    fireEvent.click(await screen.findByRole("option", { name: new RegExp(name) }), { ctrlKey: index > 0 });
  }
  const bar = barAction("打包为 tar") !== null;
  fireEvent.contextMenu(screen.getByRole("option", { name: new RegExp(names[0]!) }), { clientX: 20, clientY: 20 });
  const menu = await screen.findByRole("menu", { name: "条目操作" });
  const inMenu = within(menu).queryByRole("menuitem", { name: "打包为 tar" }) !== null;
  fireEvent.keyDown(menu, { key: "Escape" });
  return { bar, menu: inMenu };
}

it("LC-5 offers tar only when every selected item is a folder, in the bar and in the context menu", async () => {
  const drivePort: DrivePort = {
    listDirectory: async () => ({ items: [entry, folder("two", "工作资料"), folder("sys", "My Pack"), file], nextCursor: null }),
    setStarred: vi.fn(),
  };
  render(<FilesPage sessionId="s" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={vi.fn()} />);
  expect(await offeredFor(["旅行照片"])).toEqual({ bar: true, menu: true });
  expect(await offeredFor(["旅行照片", "工作资料"])).toEqual({ bar: true, menu: true });
  expect(await offeredFor(["报告"])).toEqual({ bar: false, menu: false });
  expect(await offeredFor(["旅行照片", "报告"])).toEqual({ bar: false, menu: false });
  // The system folder of the drive root is not convertible, alone or in a run.
  expect(await offeredFor(["My Pack"])).toEqual({ bar: false, menu: false });
  expect(await offeredFor(["旅行照片", "My Pack"])).toEqual({ bar: false, menu: false });
});

it("LC-5 treats a folder named My Pack below the root as an ordinary folder", async () => {
  const drivePort: DrivePort = {
    listDirectory: async ({ parentId }) => ({ items: parentId === null ? [entry] : [folder("sys", "My Pack")], nextCursor: null }),
    setStarred: vi.fn(),
  };
  render(<FilesPage sessionId="s" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={vi.fn()} />);
  fireEvent.doubleClick(await screen.findByRole("option", { name: /旅行照片/ }));
  expect(await offeredFor(["My Pack"])).toEqual({ bar: true, menu: true });
});

it("LC-5 release path: says what happens, is busy in the same frame, then shows the converted entry", async () => {
  let answer!: (value: TarPackResult) => void;
  const createTarPack = vi.fn(() => new Promise<TarPackResult>((resolve) => { answer = resolve; }));
  let receive!: (event: DriveChangeEvent) => void;
  let converted = false;
  const listDirectory = vi.fn<DrivePort["listDirectory"]>(async () => ({
    items: [converted ? { ...entry, name: "旅行照片.tar", kind: "file", category: "archive", sizeBytes: 64 } : entry], nextCursor: null,
  }));
  render(<FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={createTarPack} tarNameManagedByServer
    drivePort={{ listDirectory, subscribeChanges: (_input, onEvent) => { receive = onEvent; return () => {}; } }} />);
  fireEvent.click(await screen.findByRole("option", { name: /旅行照片/ }));
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
  expect(within(dialog).queryByRole("textbox")).toBeNull();
  expect(within(dialog).getByText(SERVER_NAME_HINT)).toBeVisible();
  const submit = within(dialog).getByRole("button", { name: "打包" });
  fireEvent.click(submit);
  fireEvent.click(submit);
  // UX-01 / LC-125 R2: the dialog closes in the same frame before the backend answers, and a second click sends nothing.
  expect(screen.queryByRole("dialog", { name: "打包为 tar" })).toBeNull();
  expect(screen.getByRole("option", { name: /旅行照片/ })).toHaveTextContent("打包中…");
  expect(createTarPack).toHaveBeenCalledOnce();
  expect(createTarPack).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["one"], originFolderId: null, fileName: "", expectedSessionId: "s" }));

  await act(async () => { answer(accepted("tar-1")); });
  expect(screen.queryByRole("dialog", { name: "打包为 tar" })).toBeNull();
  // The host reconciles the parent after the answer and publishes the change (BRW-B12): one local
  // read, no request of the page's own, and the row is the server's .tar file.
  const reads = listDirectory.mock.calls.length;
  converted = true;
  act(() => receive({ accountScope: "a", parents: [null], facets: [] }));
  expect(await screen.findByRole("option", { name: /旅行照片\.tar/ })).toBeInTheDocument();
  expect(listDirectory).toHaveBeenCalledTimes(reads + 1);
  expect(listDirectory).toHaveBeenLastCalledWith(expect.objectContaining({ localOnly: true }));
  // Still selected, but no longer a folder: the action is gone.
  expect(screen.getByRole("option", { name: /旅行照片\.tar/ })).toHaveAttribute("aria-selected", "true");
  expect(barAction("打包为 tar")).toBeNull();
});

it("LC-5 release path: a refused request closes the dialog and reopens it via 查看 with the reason", async () => {
  const createTarPack = vi.fn().mockRejectedValue({ code: "cloud.provider_failed", messageKey: "cloud.provider_failed", retry: "manual" });
  const onPublishFeedback = vi.fn();
  render(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()} onPublishFeedback={onPublishFeedback} createTarPack={createTarPack} tarNameManagedByServer />);
  fireEvent.click(await screen.findByRole("option"));
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
  fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));
  expect(screen.queryByRole("dialog", { name: "打包为 tar" })).toBeNull();
  await waitFor(() => expect(onPublishFeedback).toHaveBeenCalledWith("没有打包「旅行照片」：云端下载服务暂时不可用，请稍后重试。", "alert", expect.objectContaining({ label: "查看" })));
  const viewAction = onPublishFeedback.mock.calls[0]![2] as { label: string; onClick: () => void };
  act(() => viewAction.onClick());
  const reopened = await screen.findByRole("dialog", { name: "打包为 tar" });
  expect(within(reopened).getByText("云端下载服务暂时不可用，请稍后重试。")).toBeVisible();
  expect(within(reopened).getByRole("button", { name: "打包" })).toBeEnabled();
});

it("validates the tar dialog and submits a frozen selection", async () => {
  const createTarPack = vi.fn().mockResolvedValue(accepted("tar-1"));
  render(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={createTarPack} />);
  const row = await screen.findByRole("option");
  fireEvent.click(row);
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
  const input = within(dialog).getByRole("textbox");
  fireEvent.change(input, { target: { value: "bad/name" } });
  expect(within(dialog).getByRole("button", { name: "打包" })).toBeDisabled();
  fireEvent.change(input, { target: { value: "资料" } });
  fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));
  await waitFor(() => expect(createTarPack).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["one"], originFolderId: null, fileName: "资料", expectedSessionId: "s" })));
});

it("uses the server-owned name hint on the real adapter path while preserving fake input", () => {
  const submit = vi.fn();
  render(<TarPackDialog open originElement={null} nameEditable={false} onClose={vi.fn()} onSubmit={submit} />);
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.getByText(SERVER_NAME_HINT)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "打包" }));
  expect(submit).toHaveBeenCalledWith("");
});

it("UI-56 hides tar without the capability, shows no task panel, and a late failure becomes the batch notice", async () => {
  const createTarPack = vi.fn().mockResolvedValue(accepted("b"));
  const page = (tarTasks: TarTaskSnapshot[], pack?: typeof createTarPack) => (
    <FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={pack} tarTasks={tarTasks} />);
  const view = render(page([]));
  const row = await screen.findByRole("option");
  fireEvent.click(row);
  expect(screen.queryByRole("button", { name: "打包为 tar" })).toBeNull();
  view.rerender(page([task("a", "failed", "tar_pack_failed")], createTarPack));
  await packTheRow();
  view.rerender(page([task("b", "running"), task("a", "failed", "tar_pack_failed")], createTarPack));
  // Neither the run that is still open nor an operation of another place has a surface of its own.
  expect(document.querySelector(".mp-tar-tasks")).toBeNull();
  expect(batchNotice()).toBeNull();
  view.rerender(page([task("b", "failed", "tar_pack_failed")], createTarPack));
  expect(batchNotice()).toHaveTextContent("失败 1 项旅行照片打包失败，请稍后重试");
});

it("A1 a pack that becomes unknown in the feed settles with reconciliation", async () => {
  const createTarPack = vi.fn().mockResolvedValue(accepted("pending-pack"));
  const getTarStatus = vi.fn();
  const page = (tarTasks: TarTaskSnapshot[]) => (
    <FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()}
      createTarPack={createTarPack} getTarStatus={getTarStatus} tarTasks={tarTasks} />
  );
  const view = render(page([]));
  await packTheRow();
  expect(screen.getByRole("option")).toHaveTextContent("打包中…");
  view.rerender(page([task("pending-pack", "outcome_unknown")]));
  expect(screen.getByRole("option")).not.toHaveTextContent("打包中…");
  expect(batchNotice()).toHaveTextContent("结果未知 1 项旅行照片");
  expect(within(batchNotice()!).getByRole("button", { name: "重新核对" })).toBeEnabled();
});

it("reopens the tar dialog on a submit failure with the typed name and lets the user retry", async () => {
  const createTarPack = vi.fn().mockRejectedValue({
    code: "cloud.provider_failed", messageKey: "cloud.provider_failed", retry: "manual",
  });
  const onPublishFeedback = vi.fn();
  render(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()}
    onPublishFeedback={onPublishFeedback} createTarPack={createTarPack} />);
  const row = await screen.findByRole("option");
  fireEvent.click(row);
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
  const input = within(dialog).getByRole("textbox");
  fireEvent.change(input, { target: { value: "资料" } });
  fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));
  expect(screen.queryByRole("dialog", { name: "打包为 tar" })).toBeNull();

  await waitFor(() => expect(onPublishFeedback).toHaveBeenCalledWith("没有打包「资料」：云端下载服务暂时不可用，请稍后重试。", "alert", expect.objectContaining({ label: "查看" })));
  const viewAction = onPublishFeedback.mock.calls[0]![2] as { label: string; onClick: () => void };
  act(() => viewAction.onClick());
  const reopened = await screen.findByRole("dialog", { name: "打包为 tar" });
  expect(within(reopened).getByText("云端下载服务暂时不可用，请稍后重试。")).toBeVisible();
  expect(reopened).toBeVisible();
  expect(within(reopened).getByRole("textbox")).toHaveValue("资料");
  expect(within(reopened).getByRole("button", { name: "打包" })).not.toBeDisabled();
  fireEvent.click(within(reopened).getByRole("button", { name: "打包" }));
  await waitFor(() => expect(createTarPack).toHaveBeenCalledTimes(2));
});

it("LC-61 the row says 打包中… from the click to the end of the run, and is not packed again meanwhile", async () => {
  let answer!: (value: TarPackResult) => void;
  const createTarPack = vi.fn(() => new Promise<TarPackResult>((resolve) => { answer = resolve; }));
  const page = (tarTasks: TarTaskSnapshot[]) => (
    <FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={createTarPack} tarTasks={tarTasks}
      drivePort={{ listDirectory: async () => ({ items: [entry, folder("two", "工作资料")], nextCursor: null }) }} />);
  const view = render(page([]));
  const row = await screen.findByRole("option", { name: /旅行照片/ });
  const pack = () => {
    fireEvent.click(row);
    fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "打包为 tar" })).getByRole("button", { name: "打包" }));
  };
  const signed = () => {
    expect(row).toHaveTextContent("打包中…");
    expect(row).toHaveAttribute("data-pending", "true");
    expect(barAction("打包为 tar")).toBeNull();
  };
  const clear = () => {
    expect(row).not.toHaveTextContent("打包中…");
    expect(row).not.toHaveAttribute("data-pending");
    expect(barAction("打包为 tar")).not.toBeNull();
  };
  pack();
  signed(); // UX-01: before the backend answers
  await act(async () => { answer(accepted("tar-1")); });
  signed();
  view.rerender(page([task("tar-1", "running")]));
  signed();
  // Another folder can be packed meanwhile, but not together with the one that still runs.
  fireEvent.click(screen.getByRole("option", { name: /工作资料/ }));
  expect(barAction("打包为 tar")).not.toBeNull();
  fireEvent.click(row, { ctrlKey: true });
  expect(barAction("打包为 tar")).toBeNull();
  fireEvent.click(row);
  view.rerender(page([task("tar-1", "confirmed")]));
  clear();

  pack();
  await act(async () => { answer({ ...accepted("tar-2"), state: "failed", errorCode: "tar_folder_empty", convertedIds: [], stoppedId: "one" }); });
  clear();
  expect(batchNotice()).toHaveTextContent("失败 1 项旅行照片空文件夹不能打包");
  pack();
  await act(async () => { answer({ ...accepted("tar-3"), state: "outcome_unknown", convertedIds: [], stoppedId: "one" }); });
  clear();
  expect(batchNotice()).toHaveTextContent("结果未知 1 项旅行照片");
});

it("LC-61 a refused pack takes the sign away and offers 查看", async () => {
  const createTarPack = vi.fn().mockRejectedValue({ code: "cloud.provider_failed", messageKey: "cloud.provider_failed", retry: "manual" });
  const onPublishFeedback = vi.fn();
  render(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()} onPublishFeedback={onPublishFeedback} createTarPack={createTarPack} tarNameManagedByServer />);
  const row = await screen.findByRole("option");
  fireEvent.click(row);
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
  fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));
  expect(screen.queryByRole("dialog", { name: "打包为 tar" })).toBeNull();
  expect(row).toHaveTextContent("打包中…");
  await waitFor(() => expect(onPublishFeedback).toHaveBeenCalledWith("没有打包「旅行照片」：云端下载服务暂时不可用，请稍后重试。", "alert", expect.objectContaining({ label: "查看" })));
  expect(row).not.toHaveTextContent("打包中…");
});

it("A13 UI-56 reconciles a pack without an answer in the batch notice, rejects mismatched ids, publishes errors, and fires completion toast once", async () => {
  let resolveFirst!: (value: TarTaskSnapshot) => void;
  let rejectSecond!: (reason?: unknown) => void;
  const getTarStatus = vi.fn()
    .mockImplementationOnce(() => new Promise((resolve) => { resolveFirst = resolve; }))
    .mockImplementationOnce(() => new Promise((_, reject) => { rejectSecond = reject; }))
    .mockResolvedValueOnce(task("tar-op-1", "confirmed"));
  const onPublishFeedback = vi.fn();
  const unanswered = (operationId: string): TarPackResult =>
    ({ operationId, state: "outcome_unknown", replayed: false, errorCode: null, convertedIds: [], stoppedId: "one" });

  const firstView = render(
    <FilesPage
      sessionId="s"
      drivePort={port}
      rootResetSignal={0}
      onSessionChanged={vi.fn()}
      onPublishFeedback={onPublishFeedback}
      createTarPack={vi.fn().mockResolvedValue(unanswered("tar-op-1"))}
      getTarStatus={getTarStatus}
      tarTasks={[task("tar-op-1", "outcome_unknown")]}
    />,
  );
  await packTheRow();
  const reconcile = () => fireEvent.click(within(batchNotice()!).getByRole("button", { name: "重新核对" }));
  reconcile();
  expect(within(batchNotice()!).getByRole("button", { name: "重新核对" })).toBeDisabled();
  reconcile();
  expect(getTarStatus).toHaveBeenCalledOnce();
  expect(getTarStatus).toHaveBeenLastCalledWith({ operationId: "tar-op-1", expectedSessionId: "s" });

  // Mismatched operationId must not settle the entry.
  await act(async () => {
    resolveFirst(task("foreign-op", "confirmed"));
  });
  expect(batchNotice()).toHaveTextContent("结果未知 1 项旅行照片");
  expect(onPublishFeedback).not.toHaveBeenCalled();

  // Error publishes through existing feedback path and keeps the notice.
  reconcile();
  expect(getTarStatus).toHaveBeenCalledTimes(2);
  await act(async () => {
    rejectSecond(new Error("network failure"));
  });
  expect(batchNotice()).toHaveTextContent("结果未知 1 项旅行照片");
  expect(onPublishFeedback).toHaveBeenCalledWith(expect.any(String), "alert", undefined);

  // The matching answer ends the pack; without the toast host of the app the notice itself says so.
  reconcile();
  expect(await screen.findByText("打包完成")).toBeVisible();
  expect(screen.getByRole("button", { name: "查看" })).toBeVisible();
  expect(batchNotice()).not.toHaveTextContent("结果未知");
  firstView.unmount();

  // In App, reconciling to confirmed fires the completion toast once.
  let projection!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  let emitSnapshot!: (snapshot: CloudSnapshot) => void;
  const appGetTarStatus = vi.fn().mockResolvedValue(task("tar-app-1", "confirmed"));
  const cloudPort: CloudPort = {
    listTasks: vi.fn().mockResolvedValue({ active: [], unresolved: [], nextCursor: null }),
    createTasks: vi.fn(),
    precheck: vi.fn(),
    pickTorrent: vi.fn(),
    readClipboardMagnet: vi.fn(),
    reconcileSubmission: vi.fn(),
    setPolling: vi.fn(),
    removeTask: vi.fn(),
    createTarPack: vi.fn().mockResolvedValue(unanswered("tar-app-1")),
    getTarStatus: appGetTarStatus,
    subscribe: vi.fn(({ onEvent }) => {
      emitSnapshot = onEvent;
      onEvent({
        sessionId: "s-app",
        revision: 1,
        polling: false,
        unavailable: false,
        active: [],
        unresolved: [],
        completedCount: 0,
        failedCount: 0,
        transferredBytes: 0,
        totalBytes: 0,
        tarTasks: [task("tar-app-1", "outcome_unknown")],
      });
      return () => {};
    }),
  };
  const sessionPort = { startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() };
  const sessionControl: AppProps["sessionControl"] = {
    attach: vi.fn((receive) => { projection = receive; return () => {}; }),
    resync: vi.fn().mockResolvedValue(undefined),
    retryLogout: vi.fn(),
  };

  render(
    <App
      windowLabel="workspace"
      sessionPort={sessionPort}
      sessionControl={sessionControl}
      drivePort={port}
      cloudPort={cloudPort}
      canListCloud
    />,
  );
  act(() => {
    projection({
      phase: "authenticated",
      session: {
        sessionId: "s-app",
        accountLabel: "Synthetic",
      },
    });
  });

  await packTheRow();
  reconcile();
  await waitFor(() => expect(appGetTarStatus).toHaveBeenCalledWith({ operationId: "tar-app-1", expectedSessionId: "s-app" }));
  await waitFor(() => expect(screen.getAllByText("打包完成")).toHaveLength(1));
  expect(batchNotice()).toBeNull();

  // Re-emitting snapshot does not fire a duplicate completion toast.
  act(() => {
    emitSnapshot({
      sessionId: "s-app",
      revision: 2,
      polling: false,
      unavailable: false,
      active: [],
      unresolved: [],
      completedCount: 0,
      failedCount: 0,
      transferredBytes: 0,
      totalBytes: 0,
      tarTasks: [task("tar-app-1", "confirmed")],
    });
  });
  expect(screen.getAllByRole("status").filter((el) => el.textContent?.includes("打包完成"))).toHaveLength(1);
});

it("LC-29 submits TarPackDialog on Enter when valid and ignores invalid or IME composing", () => {
  const submit = vi.fn();
  render(<TarPackDialog open originElement={null} nameEditable onClose={vi.fn()} onSubmit={submit} />);
  const input = screen.getByRole("textbox");
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  expect(submit).not.toHaveBeenCalled();
  fireEvent.change(input, { target: { value: "bad/name" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(submit).not.toHaveBeenCalled();
  fireEvent.change(input, { target: { value: "归档资料" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(submit).toHaveBeenCalledExactlyOnceWith("归档资料");
});
