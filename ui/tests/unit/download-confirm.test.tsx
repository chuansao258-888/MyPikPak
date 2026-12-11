import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { DownloadConfirmDialog } from "../../src/features/transfers";
import type { DriveEntry } from "../../src/domain/drive";
import { port } from "./transfer-fixture";

afterEach(cleanup);

const entry: DriveEntry = {
  id: "entry-1", name: "fixture.bin", kind: "file", category: "other", sizeBytes: 100, modifiedAt: null, starred: false,
};

it("cancel closes without starting a download", async () => {
  const transferPort = port();
  const onClose = vi.fn();
  const onStartDownload = vi.fn();
  render(<DownloadConfirmDialog entries={[entry]} sessionId="session-1" transferPort={transferPort}
    onClose={onClose} onStartDownload={onStartDownload} onSessionChanged={vi.fn()} />);
  await screen.findByText("下载", { exact: true });
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(onStartDownload).not.toHaveBeenCalled();
  expect(transferPort.enqueueDownload).not.toHaveBeenCalled();
});

it("destination confirmation delegates the selected entries and grant to the hub", async () => {
  const transferPort = port();
  const onClose = vi.fn();
  const onEnqueued = vi.fn();
  const onStartDownload = vi.fn();
  render(<DownloadConfirmDialog entries={[entry]} sessionId="session-1" transferPort={transferPort}
    onClose={onClose} onEnqueued={onEnqueued} onStartDownload={onStartDownload} onSessionChanged={vi.fn()} />);
  await screen.findByText("下载", { exact: true });
  fireEvent.click(screen.getByRole("button", { name: "更改" }));
  await screen.findByText("桌面", { exact: true });
  fireEvent.click(screen.getByRole("button", { name: "确认下载" }));
  expect(onStartDownload).toHaveBeenCalledExactlyOnceWith(
    [entry], { destinationGrant: "other", destinationLabel: "桌面" }, onEnqueued,
  );
  expect(transferPort.enqueueDownload).not.toHaveBeenCalled();
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
});
