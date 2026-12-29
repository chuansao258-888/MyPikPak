// CON-P-2 supersedes the old dialog-level port contract (TransferDeleteDialog used to run
// controlTask/removeRecords and close only after the reply): execution now lives in the
// page's optimistic path (useTransferControls.executeDelete), so these behaviour checks —
// the cancel/remove request shapes, the 同时删除本地文件 checkbox and the ownership/missing
// reports — drive TransfersPage and assert the same requests.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { expectStepsAside } from "./helpers/stepsAside";
import { TransfersPage } from "../../src/features/transfers";
import type { TransferTask } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

function mountTasks(initialFilter: "active" | "completed" | "failed", ...tasks: TransferTask[]) {
  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, ...tasks) });
    return vi.fn();
  });
  render(<TransfersPage sessionId="session-1" transferPort={transferPort} initialFilter={initialFilter}
    onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  return transferPort;
}

function openDeleteFromBar() {
  const bar = document.querySelector<HTMLElement>(".mp-selection-bar");
  const button = bar?.querySelector<HTMLButtonElement>("button");
  if (!button) throw new Error("selection bar delete button missing");
  fireEvent.click(button);
}

it("cancels active tasks without requesting a record removal", async () => {
  const transferPort = mountTasks("active", task());
  fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
  openDeleteFromBar();
  // CON-P-2: the cancel-mode dialog offers no local-file checkbox.
  expect(within(screen.getByRole("dialog")).queryByRole("checkbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "取消这项下载" }));
  await waitFor(() => expect(transferPort.controlTask).toHaveBeenCalledOnce());
  expect(transferPort.controlTask).toHaveBeenCalledWith({
    transferIds: ["task-1"], action: "cancel", expectedSessionId: "session-1",
  });
  expect(transferPort.removeRecords).not.toHaveBeenCalled();
});

it("requires an explicit check to delete an owned completed file and reports a missing file", async () => {
  const transferPort = mountTasks("completed", task("completed"));
  vi.mocked(transferPort.removeRecords).mockResolvedValue({
    snapshot: snapshot(1), missingLocalFileNames: ["fixture.bin"], failedFileDeletes: [],
  });
  fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
  openDeleteFromBar();
  const checkbox = screen.getByRole("checkbox", { name: "同时删除本地文件" });
  expect(checkbox).not.toBeChecked();
  expect(screen.getByRole("button", { name: "仅移除记录" })).toBeVisible();
  fireEvent.click(checkbox);
  fireEvent.click(screen.getByRole("button", { name: "移除记录与文件" }));
  await waitFor(() => expect(screen.getByText(/以下本地文件已不存在：fixture.bin/)).toBeVisible());
  expect(transferPort.removeRecords).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-1"], deleteLocalFiles: true, expectedSessionId: "session-1",
  });
});

it("trf_r1 completed download offers open folder and delete on right click", async () => {
  const transferPort = mountTasks("completed", task("completed"));
  fireEvent.contextMenu(screen.getByRole("option", { name: /fixture.bin/ }));
  const menu = await screen.findByRole("menu", { name: "传输操作" });
  expect(within(menu).getByRole("menuitem", { name: "打开文件夹" })).toBeVisible();
  expect(within(menu).getByRole("menuitem", { name: "删除" })).toBeVisible();
  fireEvent.click(within(menu).getByRole("menuitem", { name: "打开文件夹" }));
  await waitFor(() => expect(transferPort.reveal).toHaveBeenCalledWith({ transferId: "task-1", expectedSessionId: "session-1" }));
});

const menuNames = (menu: HTMLElement) => within(menu).getAllByRole("menuitem").map((item) => item.textContent);

for (const state of ["completed", "paused", "running", "failed"] as const) {
  it(`B4 a right click on one ${state} row opens the same entries as its buttons`, async () => {
    mountTasks(state === "completed" ? "completed" : "active", task(state));
    const row = screen.getByRole("option", { name: /fixture.bin/ });
    const fromButtons = within(row).getAllByRole("button")
      .map((button) => (button.getAttribute("aria-label") ?? button.textContent ?? "").replace("fixture.bin", "").trim());
    fireEvent.contextMenu(row, { clientX: 40, clientY: 40 });
    const fromRightClick = menuNames(await screen.findByRole("menu", { name: "传输操作" }));
    expect(fromRightClick).toEqual(fromButtons);
    expect(fromRightClick.length).toBeGreaterThan(1);
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  });
}

it("B4 a right click on several selected rows keeps the actions of the whole selection", async () => {
  mountTasks("active", task("running"), { ...task("paused"), transferId: "task-2", name: "second.bin" });
  fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
  fireEvent.click(screen.getByRole("option", { name: /second.bin/ }), { ctrlKey: true });
  fireEvent.contextMenu(screen.getByRole("option", { name: /second.bin/ }), { clientX: 40, clientY: 40 });
  expect(menuNames(await screen.findByRole("menu", { name: "传输操作" }))).toEqual(["删除"]);
});

it("chk_1_paused_records_offer_delete_files_option", async () => {
  const transferPort = mountTasks("active", task("paused"));
  fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
  openDeleteFromBar();
  const checkbox = screen.getByRole("checkbox", { name: "同时删除本地文件" });
  expect(checkbox).toBeVisible();
  expect(checkbox).toBeEnabled();
  expect(checkbox).not.toBeChecked();
  expect(document.querySelector(".mp-delete-divider")).toBeNull();
  expect(document.querySelector(".mp-checkbox-hint")).toBeNull();
  fireEvent.click(checkbox);
  expect(screen.getByRole("button", { name: "移除记录与文件" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "移除记录与文件" }));
  await waitFor(() => expect(transferPort.removeRecords).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-1"], deleteLocalFiles: true, expectedSessionId: "session-1",
  }));
});

it("chk_1_completed_records_show_single_line_option", () => {
  mountTasks("completed", task("completed"));
  fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
  openDeleteFromBar();
  const checkbox = screen.getByRole("checkbox", { name: "同时删除本地文件" });
  expect(checkbox).toBeVisible();
  expect(checkbox).toBeEnabled();
  expect(checkbox).not.toBeChecked();
  expect(screen.getByText("同时删除本地文件")).toBeVisible();
  expect(document.querySelector(".mp-checkbox-hint")).toBeNull();
  expect(document.querySelector(".mp-delete-divider")).toBeNull();
});

it("mixed removal passes deleteLocalFiles for the terminal subset only", async () => {
  const transferPort = mountTasks("active",
    task("running"),
    { ...task("paused"), transferId: "task-2", name: "second.bin" },
  );
  fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
  fireEvent.click(screen.getByRole("option", { name: /second.bin/ }), { ctrlKey: true });
  openDeleteFromBar();
  fireEvent.click(screen.getByRole("checkbox", { name: "同时删除本地文件" }));
  fireEvent.click(screen.getByRole("button", { name: "移除记录与文件" }));
  await waitFor(() => expect(transferPort.removeRecords).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-2"], deleteLocalFiles: true, expectedSessionId: "session-1",
  }));
  expect(transferPort.controlTask).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-1"], action: "cancel", expectedSessionId: "session-1",
  });
});

it("LC-31(b) remove dialog labels a running upload task as 上传中", () => {
  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, { ...task("running"), queueKind: "upload", name: "up.iso" }) });
    return vi.fn();
  });
  render(<TransfersPage sessionId="session-1" transferPort={transferPort} queueKind="upload" initialFilter="active"
    onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  fireEvent.click(screen.getByRole("option", { name: /up.iso/ }));
  openDeleteFromBar();
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("上传中")).toBeVisible();
  expect(within(dialog).queryByText("下载中")).toBeNull();
});

it("lc126_transfer_delete_steps_aside", async () => {
  let rejectRemove!: (error: unknown) => void;
  const transferPort = mountTasks("completed", task("completed"));
  vi.mocked(transferPort.removeRecords).mockImplementation(
    () => new Promise((_, reject) => { rejectRemove = reject; }),
  );
  fireEvent.click(screen.getByRole("option", { name: /fixture.bin/ }));
  openDeleteFromBar();
  const dialog = screen.getByRole("dialog");
  await expectStepsAside({
    confirm: () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "仅移除记录" }));
    },
    fail: async () => {
      await waitFor(() => expect(rejectRemove).toBeTypeOf("function"));
      rejectRemove(new Error("remove failed"));
    },
    expectAfterFailure: () => {
      expect(screen.getByRole("option", { name: /fixture.bin/ })).toBeVisible();
    },
  });
});
