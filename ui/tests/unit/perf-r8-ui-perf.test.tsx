import { act, cleanup, render, renderHook, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import { TransfersPage, type TransferEvent } from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(() => { cleanup(); vi.useRealTimers(); });

it("perf_r8_transfer_hub_coalesces_running_deltas_and_flushes_terminal_immediately", () => {
  vi.useFakeTimers();
  const source = port();
  let receive!: (event: TransferEvent) => void;
  vi.mocked(source.subscribe).mockImplementation(({ onEvent }) => {
    receive = onEvent;
    onEvent({ kind: "snapshot", ...snapshot(0, task()) });
    return vi.fn();
  });
  const options = {
    sessionId: "session-1", activeSessionIdRef: { current: "session-1" }, transferPort: source,
    canDownload: true, canUpload: false, canListCloud: false, cloudSnapshot: null,
    setActivePage: vi.fn(), setContentRevision: vi.fn(),
  };
  const { result, unmount } = renderHook(() => useTransferHub(options));
  act(() => {
    receive({ kind: "delta", sessionId: "session-1", revision: 1, update: { type: "task", task: { ...task(), transferredBytes: 40 } } });
    receive({ kind: "delta", sessionId: "session-1", revision: 2, update: { type: "task", task: { ...task(), transferredBytes: 60 } } });
  });
  expect(result.current.transferTasks[0]?.transferredBytes).toBe(25);
  act(() => vi.advanceTimersByTime(199));
  expect(result.current.transferTasks[0]?.transferredBytes).toBe(25);
  act(() => vi.advanceTimersByTime(1));
  expect(result.current.transferTasks[0]?.transferredBytes).toBe(60);
  act(() => {
    receive({ kind: "delta", sessionId: "session-1", revision: 3, update: { type: "task", task: { ...task(), transferredBytes: 70 } } });
    receive({ kind: "delta", sessionId: "session-1", revision: 4, update: { type: "task", task: task("completed") } });
  });
  expect(result.current.transferTasks[0]?.state).toBe("completed");
  expect(vi.getTimerCount()).toBe(0);
  unmount();
});

it("perf_r8_transfers_page_virtualizes_large_queue", () => {
  const source = port();
  const tasks = Array.from({ length: 500 }, (_, index) => ({ ...task(), transferId: `task-${index}`, name: `file-${index}` }));
  vi.mocked(source.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, ...tasks) });
    return vi.fn();
  });
  render(<TransfersPage sessionId="session-1" transferPort={source} onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  expect(screen.getAllByRole("option").length).toBeLessThan(60);
  expect(screen.getByText("file-499")).toBeVisible();
});
