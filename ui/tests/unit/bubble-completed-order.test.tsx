import { fireEvent, render, renderHook, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import type { CloudSnapshot, CloudTask } from "../../src/domain/cloud";
import type { CloudPort } from "../../src/features/cloud-downloads";
import { FloatingBubble } from "../../src/features/floating-bubble";
import type { TransferTask } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

const at = (hour: number) => `2026-12-25T${String(hour).padStart(2, "0")}:00:00.000Z`;
const transfer = (transferId: string, overrides: Partial<TransferTask>): TransferTask =>
  ({ ...task("completed"), transferId, name: transferId, ...overrides });
const cloudTask = (taskId: string, state: CloudTask["state"], hour: number): CloudTask =>
  ({ taskId, kind: "url", state, fileName: taskId, sizeBytes: 1, progressPermille: 1000, errorCode: null, completedAt: at(hour) });

/** The rows of the tab 完成 as the bubble gets them, from one snapshot of each queue. */
function summaryOf(transfers: TransferTask[], finished: CloudTask[]) {
  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, ...transfers) });
    return vi.fn();
  });
  const cloudSnapshot: CloudSnapshot = {
    sessionId: "session-1", revision: 1, polling: true, unavailable: false, active: [], unresolved: [], finished,
    completedCount: finished.filter((item) => item.state === "completed").length,
    failedCount: finished.filter((item) => item.state === "failed").length, transferredBytes: 0, totalBytes: 0,
  };
  const cloudPort = { listTasks: vi.fn() } as unknown as CloudPort;
  const options = {
    sessionId: "session-1", activeSessionIdRef: { current: "session-1" }, transferPort, canDownload: true, canUpload: true,
    cloudPort, canListCloud: true, cloudSnapshot, setActivePage: vi.fn(), setContentRevision: vi.fn(),
  };
  const { result } = renderHook(() => useTransferHub(options));
  expect(cloudPort.listTasks).not.toHaveBeenCalled();
  return result.current.queueSummary!;
}

it("UI-64 the tab 完成 lists all three queues by the time they ended, newest first", () => {
  const summary = summaryOf([
    transfer("old", { completedAt: at(8) }),
    transfer("failed-1", { state: "failed", completedAt: null }),
    transfer("new", { completedAt: at(12) }),
    transfer("up", { queueKind: "upload", completedAt: at(10) }),
    transfer("failed-2", { state: "failed", completedAt: null }),
  ], [cloudTask("cloud-new", "completed", 13), cloudTask("cloud-old", "failed", 9)]);
  // A failed transfer has no time of its own: those stand last, the newest record first.
  expect(summary.completedRows!.map((item) => item.taskId))
    .toEqual(["cloud-new", "new", "up", "cloud-old", "old", "failed-2", "failed-1"]);
  expect(summary.completedRows![0]).toMatchObject({ source: "cloud", name: "cloud-new", state: "completed" });
});

it("UI-64 the panel shows the finished cloud task on top and counts every row once", () => {
  const summary = summaryOf([transfer("old", { completedAt: at(8) }), transfer("bad", { state: "failed", completedAt: null })],
    [cloudTask("cloud-new", "completed", 13)]);
  render(<FloatingBubble sessionId="session-1" summary={summary} onOpenCreate={vi.fn()} onOpenFull={vi.fn()} onOpenFailed={vi.fn()} />);
  fireEvent.pointerEnter(document.querySelector(".mp-bubble-anchor")!);
  const panel = screen.getByRole("region", { name: "传输摘要" });
  fireEvent.click(within(panel).getByRole("tab", { name: "完成" }));
  const rows = [...panel.querySelectorAll(".mp-bubble-recent-row")];
  expect(rows.map((item) => item.querySelector(".mp-bubble-source")!.textContent)).toEqual(["云端", "下载", "下载"]);
  expect(rows[0]).toHaveTextContent("cloud-new");
  expect(panel).toHaveTextContent("共 3 项任务");
});
