import { act, cleanup, renderHook, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion } from "../../src/components";
import type { DriveEntry } from "../../src/domain/drive";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import type { TransferPort } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

const entry: DriveEntry = { id: "entry-1", name: "one.bin", kind: "file", category: "other", sizeBytes: 10, modifiedAt: null, starred: false };
const destination = { destinationGrant: "grant-1", destinationLabel: "下载" };

function createHub(transferPort: TransferPort) {
  const activeSessionIdRef = { current: "session-1" };
  const onEnqueuedNotice = vi.fn();
  const wrapper = ({ children }: { children: ReactNode }) => (
    <FeedbackProvider dismissLabel="关闭">
      {children}
      <FeedbackRegion id="app" />
    </FeedbackProvider>
  );
  const hook = renderHook(() => useTransferHub({
    sessionId: "session-1", activeSessionIdRef, transferPort,
    canDownload: true, canUpload: true, canListCloud: false, cloudSnapshot: null,
    askBeforeDownload: true, setActivePage: vi.fn(), setContentRevision: vi.fn(),
    onEnqueuedNotice,
  }), { wrapper });
  return { ...hook, onEnqueuedNotice };
}

describe("FB-24 local download notices", () => {
  it("shows 文件下载中，请勿重复创建 for an entry already active in the local queue", async () => {
    const transferPort = port();
    const running = { ...task("running"), sourceEntryId: entry.id, name: entry.name };
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...snapshot(1, running) });
      return vi.fn();
    });
    const { result, onEnqueuedNotice } = createHub(transferPort);
    await waitFor(() => expect(result.current.transferSnapshotReady).toBe(true));
    await waitFor(() => expect(result.current.transferRows.some((row) => row.state === "running")).toBe(true));
    act(() => result.current.startDownload([entry], destination));
    expect(transferPort.enqueueDownload).not.toHaveBeenCalled();
    const notice = screen.getByRole("alert");
    expect(notice).toHaveTextContent("文件下载中，请勿重复创建。");
    expect(notice).toHaveClass("mp-inline-notice", "mp-inline-notice--error");
    expect(onEnqueuedNotice.mock.calls.filter(([, icon]) => icon === "alert")).toEqual([]);
  });

  it("shows 本地已存在的文件将不会被重新下载 when the backend skipped existing files", async () => {
    const transferPort = port();
    vi.mocked(transferPort.enqueueDownload).mockResolvedValue({
      acceptedTransferIds: [],
      partialFailures: [],
      snapshot: snapshot(1),
      skippedExistingCount: 1,
    } as Awaited<ReturnType<TransferPort["enqueueDownload"]>>);
    const { result, onEnqueuedNotice } = createHub(transferPort);
    act(() => result.current.startDownload([entry], destination));
    await waitFor(() =>
      expect(onEnqueuedNotice).toHaveBeenLastCalledWith("本地已存在的文件将不会被重新下载", "check", expect.any(Object)),
    );
    expect(result.current.transferNotice).toBeNull();
  });
});
