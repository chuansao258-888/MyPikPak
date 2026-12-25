import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import type { CloudPort, CloudSnapshot } from "../../src/features/cloud-downloads/state/types";
import { FilesPage, type DriveChangeEvent, type DriveEntry, type DrivePort } from "../../src/features/files";
import { TarPackDialog } from "../../src/features/files/dialogs/TarPackDialog";

const folder = (id: string, name: string): DriveEntry => ({ id, name, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false });
const file: DriveEntry = { id: "file", name: "报告.pdf", kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false };
// LC-5: only folders can be packed, so the shared fixture is a folder.
const entry = folder("one", "旅行照片");
const port: DrivePort = { listDirectory: async () => ({ items: [entry], nextCursor: null }) };
const SERVER_NAME_HINT = "文件夹会在原位置变成一个 .tar 文件，文件名由服务器决定。";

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
  let answer!: (value: { operationId: string; state: "pending"; replayed: boolean; errorCode: null }) => void;
  const createTarPack = vi.fn(() => new Promise<{ operationId: string; state: "pending"; replayed: boolean; errorCode: null }>((resolve) => { answer = resolve; }));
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
  // UX-01: the pressed button is busy before the backend answers, and a second click sends nothing.
  expect(submit).toHaveAttribute("aria-busy", "true");
  expect(createTarPack).toHaveBeenCalledOnce();
  expect(createTarPack).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["one"], originFolderId: null, fileName: "", expectedSessionId: "s" }));

  await act(async () => { answer({ operationId: "tar-1", state: "pending", replayed: false, errorCode: null }); });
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

it("LC-5 release path: a refused request keeps the card open with the reason", async () => {
  const createTarPack = vi.fn().mockRejectedValue({ code: "cloud.provider_failed", messageKey: "cloud.provider_failed", retry: "manual" });
  render(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={createTarPack} tarNameManagedByServer />);
  fireEvent.click(await screen.findByRole("option"));
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  const dialog = screen.getByRole("dialog", { name: "打包为 tar" });
  fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));
  expect(await within(dialog).findByText("云端下载服务暂时不可用，请稍后重试。")).toBeVisible();
  expect(within(dialog).getByRole("button", { name: "打包" })).toBeEnabled();
});

it("validates the tar dialog and submits a frozen selection", async () => {
  const createTarPack = vi.fn().mockResolvedValue({ operationId: "tar-1", state: "pending", replayed: false, errorCode: null });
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
  render(<TarPackDialog open busy={false} originElement={null} nameEditable={false} onClose={vi.fn()} onSubmit={submit} />);
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.getByText(SERVER_NAME_HINT)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "打包" }));
  expect(submit).toHaveBeenCalledWith("");
});

it("hides tar affordance without the complete adapter capability and projects task states", async () => {
  const view = render(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  const row = await screen.findByRole("option");
  fireEvent.click(row);
  expect(screen.queryByRole("button", { name: "打包为 tar" })).toBeNull();
  view.rerender(<FilesPage sessionId="s" drivePort={port} rootResetSignal={0} onSessionChanged={vi.fn()} createTarPack={vi.fn()}
    tarTasks={[{ operationId: "a", state: "running", fileName: "已选项目.tar", originLabel: null, errorCode: null }, { operationId: "b", state: "failed", fileName: "失败.tar", originLabel: null, errorCode: "tar_pack_failed" }]} />);
  expect(screen.getByText("打包中 · 云端处理")).toBeInTheDocument();
  expect(screen.getByText("打包失败")).toBeInTheDocument();
  expect(screen.getAllByRole("progressbar").length).toBeGreaterThan(0);
});

it("keeps the tar dialog open on a submit failure with the typed name and lets the user retry", async () => {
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

  expect(await within(dialog).findByText("云端下载服务暂时不可用，请稍后重试。")).toBeVisible();
  expect(screen.getByRole("dialog", { name: "打包为 tar" })).toBeVisible();
  expect(input).toHaveValue("资料");
  expect(within(dialog).getByRole("button", { name: "打包" })).not.toBeDisabled();
  expect(onPublishFeedback).not.toHaveBeenCalled();
  fireEvent.click(within(dialog).getByRole("button", { name: "打包" }));
  await waitFor(() => expect(createTarPack).toHaveBeenCalledTimes(2));
});

it("reconciles an outcome_unknown tar row, disables while in flight, rejects mismatched ids, publishes errors, and fires completion toast once", async () => {
  let resolveFirst!: (value: { operationId: string; state: "confirmed" | "outcome_unknown"; fileName: string | null; originLabel: string | null; errorCode: string | null }) => void;
  let rejectSecond!: (reason?: unknown) => void;
  const getTarStatus = vi.fn()
    .mockImplementationOnce(() => new Promise((resolve) => { resolveFirst = resolve; }))
    .mockImplementationOnce(() => new Promise((_, reject) => { rejectSecond = reject; }))
    .mockResolvedValueOnce({ operationId: "tar-op-1", state: "confirmed", fileName: "资料.tar", originLabel: null, errorCode: null });
  const onPublishFeedback = vi.fn();

  const firstView = render(
    <FilesPage
      sessionId="s"
      drivePort={port}
      rootResetSignal={0}
      onSessionChanged={vi.fn()}
      onPublishFeedback={onPublishFeedback}
      createTarPack={vi.fn()}
      getTarStatus={getTarStatus}
      tarTasks={[{ operationId: "tar-op-1", state: "outcome_unknown", fileName: "资料.tar", originLabel: null, errorCode: null }]}
    />,
  );

  const reconcileBtn = screen.getByRole("button", { name: "重新核对" });
  fireEvent.click(reconcileBtn);
  expect(reconcileBtn).toBeDisabled();

  // Mismatched operationId must not override the row.
  await act(async () => {
    resolveFirst({ operationId: "foreign-op", state: "confirmed", fileName: "wrong.tar", originLabel: null, errorCode: null });
  });
  await waitFor(() => expect(reconcileBtn).not.toBeDisabled());
  expect(screen.getByText("等待核对状态")).toBeInTheDocument();

  // Error publishes through existing feedback path and re-enables button.
  fireEvent.click(reconcileBtn);
  expect(reconcileBtn).toBeDisabled();
  await act(async () => {
    rejectSecond(new Error("network failure"));
  });
  await waitFor(() => expect(reconcileBtn).not.toBeDisabled());
  expect(onPublishFeedback).toHaveBeenCalledWith(expect.any(String), "alert", undefined);

  // Matching confirmed snapshot updates the row in FilesPage.
  fireEvent.click(reconcileBtn);
  await waitFor(() => expect(screen.getByText("打包完成")).toBeInTheDocument());
  firstView.unmount();

  // In App, reconciling to confirmed applies the override and fires the completion toast once.
  let projection!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  let emitSnapshot!: (snapshot: CloudSnapshot) => void;
  const appGetTarStatus = vi.fn().mockResolvedValue({
    operationId: "tar-app-1",
    state: "confirmed",
    fileName: "归档.tar",
    originLabel: null,
    errorCode: null,
  });
  const cloudPort: CloudPort = {
    listTasks: vi.fn().mockResolvedValue({ active: [], unresolved: [], nextCursor: null }),
    createTasks: vi.fn(),
    precheck: vi.fn(),
    pickTorrent: vi.fn(),
    readClipboardMagnet: vi.fn(),
    reconcileSubmission: vi.fn(),
    setPolling: vi.fn(),
    removeTask: vi.fn(),
    createTarPack: vi.fn(),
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
        tarTasks: [{ operationId: "tar-app-1", state: "outcome_unknown", fileName: "归档.tar", originLabel: null, errorCode: null }],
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

  const appReconcileBtn = await screen.findByRole("button", { name: "重新核对" });
  fireEvent.click(appReconcileBtn);
  await waitFor(() => expect(appGetTarStatus).toHaveBeenCalledWith({ operationId: "tar-app-1", expectedSessionId: "s-app" }));
  await waitFor(() => expect(screen.getAllByText("打包完成")).toHaveLength(2));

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
      tarTasks: [{ operationId: "tar-app-1", state: "confirmed", fileName: "归档.tar", originLabel: null, errorCode: null }],
    });
  });
  expect(screen.getAllByRole("status").filter((el) => el.textContent?.includes("打包完成"))).toHaveLength(1);
});

it("LC-29 submits TarPackDialog on Enter when valid and ignores invalid or IME composing", () => {
  const submit = vi.fn();
  render(<TarPackDialog open busy={false} originElement={null} nameEditable onClose={vi.fn()} onSubmit={submit} />);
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
