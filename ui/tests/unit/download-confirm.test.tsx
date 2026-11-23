import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { DownloadConfirmDialog } from "../../src/features/transfers";
import type { DriveEntry } from "../../src/domain/drive";
import { deferred, port, snapshot } from "./transfer-fixture";

afterEach(cleanup);

const entry: DriveEntry = {
  id: "entry-1", name: "fixture.bin", kind: "file", category: "other", sizeBytes: 100, modifiedAt: null, starred: false,
};

function open(transferPort = port()) {
  const onClose = vi.fn();
  const onEnqueued = vi.fn();
  render(<DownloadConfirmDialog entries={[entry]} sessionId="session-1" transferPort={transferPort}
    onClose={onClose} onEnqueued={onEnqueued} onSessionChanged={vi.fn()} />);
  return { transferPort, onClose, onEnqueued };
}

it("cancel closes without enqueuing", async () => {
  const { transferPort, onClose } = open();
  await screen.findByText("下载", { exact: true });
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(onClose).toHaveBeenCalledOnce();
  expect(transferPort.enqueueDownload).not.toHaveBeenCalled();
});

it("changes the destination, fences repeated submit, and stays open for an empty result", async () => {
  const transferPort = port();
  const result = deferred<Awaited<ReturnType<typeof transferPort.enqueueDownload>>>();
  vi.mocked(transferPort.enqueueDownload).mockReturnValue(result.promise);
  const { onEnqueued } = open(transferPort);
  await screen.findByText("下载", { exact: true });
  fireEvent.click(screen.getByRole("button", { name: "更改" }));
  await screen.findByText("桌面", { exact: true });
  const confirm = screen.getByRole("button", { name: "确认下载" });
  fireEvent.click(confirm);
  expect(confirm).toBeDisabled();
  fireEvent.click(confirm);
  expect(transferPort.enqueueDownload).toHaveBeenCalledExactlyOnceWith({
    entryIds: [entry.id], destinationGrant: "other", expectedSessionId: "session-1", requestId: expect.any(String),
  });
  result.resolve({ acceptedTransferIds: [], snapshot: snapshot(1), partialFailures: [] });
  await waitFor(() => expect(screen.getByText(/文件夹为空/)).toBeVisible());
  expect(onEnqueued).not.toHaveBeenCalled();
});
