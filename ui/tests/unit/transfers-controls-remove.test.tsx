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

it("keeps deletion unavailable for paused records", () => {
  open([task("paused")]);
  expect(screen.getByRole("checkbox")).toBeDisabled();
});
