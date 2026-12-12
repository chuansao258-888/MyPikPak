// CON-P-2 supersedes the old dialog-level port contract (TransferDeleteDialog used to run
// controlTask/removeRecords and close only after the reply): execution now lives in the
// page's optimistic path (useTransferControls.executeDelete), so these behaviour checks —
// the cancel/remove request shapes, the 同时删除本地文件 checkbox and the ownership/missing
// reports — drive TransfersPage and assert the same requests.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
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
