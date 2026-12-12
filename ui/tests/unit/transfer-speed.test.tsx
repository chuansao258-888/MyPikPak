import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TransfersPage, type TransferTask } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

function runningTask(id: string, speedBytesPerSec: number | null, overrides: Partial<TransferTask> = {}): TransferTask {
  return { ...task("running"), transferId: id, name: `${id}.bin`, speedBytesPerSec, ...overrides };
}

function renderPage(transferPort: ReturnType<typeof port>, tasks: TransferTask[], props: Partial<Parameters<typeof TransfersPage>[0]> = {}) {
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, ...tasks) });
    return vi.fn();
  });
  return render(<TransfersPage sessionId="session-1" transferPort={transferPort}
    onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} {...props} />);
}

it("trf_ui_03_row_speed_only_when_running", () => {
  const { container } = renderPage(port(), [
    runningTask("r1", 262144),
    runningTask("r2", null),
    runningTask("r3", 0),
    { ...task("paused"), transferId: "p1", name: "p1.bin", speedBytesPerSec: 262144 },
    { ...task("completed"), transferId: "c1", name: "c1.bin", speedBytesPerSec: 262144 },
  ]);
  const speeds = Array.from(container.querySelectorAll(".mp-task-speed")).map((node) => node.textContent);
  expect(speeds).toEqual(["256.0 KB/s"]);
  const statusTexts = Array.from(container.querySelectorAll(".mp-task-status-text")).map((node) => node.textContent ?? "");
  expect(statusTexts.filter((text) => text.includes("/s"))).toHaveLength(1);
});

it("trf_ui_03_total_sums_running_tasks_of_current_queue", () => {
  const { container } = renderPage(port(), [
    runningTask("r1", 262144),
    runningTask("r2", 131072),
    { ...task("paused"), transferId: "p1", name: "p1.bin", speedBytesPerSec: 524288 },
    runningTask("u1", 1048576, { queueKind: "upload" }),
  ]);
  const total = container.querySelector<HTMLElement>(".mp-transfer-total-speed");
  expect(total).not.toBeNull();
  expect(total!.getAttribute("aria-label")).toBe("总下载速度 384.0 KB/s");
  expect(total!.textContent).toBe("384.0 KB/s");
  expect(total!.querySelector('[data-icon="download"]')).not.toBeNull();
  expect(screen.queryByText("1.0 MB/s")).toBeNull();
});

it("trf_ui_03_total_hidden_without_running", () => {
  const { container } = renderPage(port(), [
    { ...task("paused"), transferId: "p1", name: "p1.bin", speedBytesPerSec: 262144 },
    { ...task("failed"), transferId: "f1", name: "f1.bin", speedBytesPerSec: 262144 },
    { ...task("completed"), transferId: "c1", name: "c1.bin", speedBytesPerSec: null },
  ]);
  expect(container.querySelector(".mp-transfer-total-speed")).toBeNull();
});

it("trf_ui_03_upload_tab_uses_upload_label", () => {
  const { container } = renderPage(port(), [
    runningTask("d1", 131072),
    runningTask("u1", 262144, { queueKind: "upload" }),
  ], { queueKind: "upload", canUpload: true });
  const total = container.querySelector<HTMLElement>(".mp-transfer-total-speed");
  expect(total).not.toBeNull();
  expect(total!.getAttribute("aria-label")).toBe("总上传速度 256.0 KB/s");
  expect(total!.textContent).toBe("256.0 KB/s");
  expect(total!.querySelector('[data-icon="upload"]')).not.toBeNull();
  expect(total!.querySelector('[data-icon="download"]')).toBeNull();
});
