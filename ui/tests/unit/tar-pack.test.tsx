import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import type { CloudPort, CloudSnapshot } from "../../src/features/cloud-downloads/state/types";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import { TarPackDialog } from "../../src/features/files/dialogs/TarPackDialog";

const entry: DriveEntry = { id: "one", name: "报告.pdf", kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false };
const port: DrivePort = { listDirectory: async () => ({ items: [entry], nextCursor: null }) };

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
  expect(screen.getByText("产物名称由服务端决定")).toBeInTheDocument();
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
