import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TransferDeleteDialog } from "../../src/features/transfers/dialogs/TransferDeleteDialog";
import type { TransferTask } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

function open(tasks: TransferTask[], transferPort = port()) {
  const onClose = vi.fn();
  const onNotice = vi.fn();
  render(<TransferDeleteDialog tasks={tasks} sessionId="session-1" transferPort={transferPort}
    onClose={onClose} onSnapshot={vi.fn()} onNotice={onNotice} onSessionChanged={vi.fn()} />);
  return { transferPort, onClose, onNotice };
}

it("cancels active tasks without requesting a record removal", async () => {
  const { transferPort, onClose } = open([task()]);
  expect(screen.queryByRole("checkbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "取消这项下载" }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(transferPort.controlTask).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-1"], action: "cancel", expectedSessionId: "session-1",
  });
  expect(transferPort.removeRecords).not.toHaveBeenCalled();
});

it("requires an explicit check to delete an owned completed file and reports a missing file", async () => {
  const transferPort = port();
  vi.mocked(transferPort.removeRecords).mockResolvedValue({
    snapshot: snapshot(1), missingLocalFileNames: ["fixture.bin"], failedFileDeletes: [],
  });
  const { onNotice } = open([task("completed")], transferPort);
  const checkbox = screen.getByRole("checkbox", { name: "同时删除本地文件" });
  expect(checkbox).not.toBeChecked();
  expect(screen.getByRole("button", { name: "仅移除记录" })).toBeVisible();
  fireEvent.click(checkbox);
  fireEvent.click(screen.getByRole("button", { name: "移除记录与文件" }));
  await waitFor(() => expect(onNotice).toHaveBeenCalledWith("error", expect.stringContaining("fixture.bin")));
  expect(transferPort.removeRecords).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-1"], deleteLocalFiles: true, expectedSessionId: "session-1",
  });
});

it("chk_1_paused_records_offer_delete_files_option", async () => {
  const transferPort = port();
  open([task("paused")], transferPort);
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
  open([task("completed")]);
  const checkbox = screen.getByRole("checkbox", { name: "同时删除本地文件" });
  expect(checkbox).toBeVisible();
  expect(checkbox).toBeEnabled();
  expect(checkbox).not.toBeChecked();
  expect(screen.getByText("同时删除本地文件")).toBeVisible();
  expect(document.querySelector(".mp-checkbox-hint")).toBeNull();
  expect(document.querySelector(".mp-delete-divider")).toBeNull();
});

it("mixed removal passes deleteLocalFiles for the terminal subset only", async () => {
  const transferPort = port();
  open([
    task("running"),
    { ...task("paused"), transferId: "task-2", name: "second.bin" },
  ], transferPort);
  fireEvent.click(screen.getByRole("checkbox", { name: "同时删除本地文件" }));
  fireEvent.click(screen.getByRole("button", { name: "移除记录与文件" }));
  await waitFor(() => expect(transferPort.removeRecords).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-2"], deleteLocalFiles: true, expectedSessionId: "session-1",
  }));
  expect(transferPort.controlTask).toHaveBeenCalledExactlyOnceWith({
    transferIds: ["task-1"], action: "cancel", expectedSessionId: "session-1",
  });
});
