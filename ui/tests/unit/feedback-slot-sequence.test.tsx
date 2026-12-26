// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion, SelectionActionBar, Toast } from "../../src/components";
import { useAppFeedback } from "../../src/app/hooks/useAppFeedback";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import type { AppRoute } from "../../src/app/routes";
import type { DriveEntry } from "../../src/domain/drive";
import type { TransferPort } from "../../src/features/transfers";
import { deferred, snapshot, task } from "./transfer-fixture";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  delete document.documentElement.dataset.reducedMotion;
});

const toastCss = fs.readFileSync(
  path.resolve(process.cwd(), "src/components/styles/components/toast.css"),
  "utf8",
);

function SlotHarness({ keepSelection = false }: { keepSelection?: boolean }) {
  const feedback = useAppFeedback();
  const [selected, setSelected] = useState(true);
  return (
    <div className="mp-shell">
      <SelectionActionBar menuLabel="所选项操作" open={selected} groups={[]} />
      <button
        type="button"
        onClick={() => {
          if (!keepSelection) setSelected(false);
          feedback.publishFeedback("已加入下载队列", "check", { label: "查看", onClick: () => undefined });
        }}
      >
        confirm
      </button>
      {feedback.appToast ? (
        <Toast
          key={feedback.appToast.key}
          message={feedback.appToast.message}
          icon={feedback.appToast.icon}
          action={feedback.appToast.action}
          renewal={feedback.appToast.renewal}
          onDone={feedback.dismissAppToast}
        />
      ) : null}
    </div>
  );
}

describe("FB-06 sequential selection-bar -> toast slot (user 2026-12-19)", () => {
  it("bar closes: no toast before the 154 ms exit window, then the toast mounts", () => {
    vi.useFakeTimers();
    render(<SlotHarness />);
    fireEvent.click(screen.getByRole("button", { name: "confirm" }));
    expect(document.querySelector(".mp-selection-bar")?.getAttribute("data-open")).toBe("false");
    expect(document.querySelector(".mp-toast")).toBeNull();

    act(() => { vi.advanceTimersByTime(0); });
    expect(document.querySelector(".mp-toast")).toBeNull();
    act(() => { vi.advanceTimersByTime(153); });
    expect(document.querySelector(".mp-toast")).toBeNull();
    act(() => { vi.advanceTimersByTime(1); });
    expect(document.querySelector(".mp-toast")).not.toBeNull();
    expect(screen.getByText("已加入下载队列")).toBeInTheDocument();
  });

  it("selection kept: the toast mounts steadily above the bar (108 px state, no wait)", () => {
    vi.useFakeTimers();
    render(<SlotHarness keepSelection />);
    fireEvent.click(screen.getByRole("button", { name: "confirm" }));
    act(() => { vi.advanceTimersByTime(0); });
    const bar = document.querySelector(".mp-selection-bar");
    const toast = document.querySelector(".mp-toast");
    expect(bar?.getAttribute("data-open")).toBe("true");
    expect(toast).not.toBeNull();
    expect(toast).toHaveClass("mp-toast");
    expect(toastCss).toMatch(/\.mp-shell:has\(\.mp-selection-bar\[data-open="true"\]\) \.mp-toast\s*\{[^}]*bottom: 108px/);
  });

  it("LC-24b reduced motion waits for the 120 ms exit window", () => {
    vi.useFakeTimers();
    document.documentElement.dataset.reducedMotion = "true";
    render(<SlotHarness />);
    fireEvent.click(screen.getByRole("button", { name: "confirm" }));
    expect(document.querySelector(".mp-toast")).toBeNull();
    act(() => { vi.advanceTimersByTime(119); });
    expect(document.querySelector(".mp-toast")).toBeNull();
    act(() => { vi.advanceTimersByTime(1); });
    expect(document.querySelector(".mp-toast")).not.toBeNull();
  });
});

const entries: DriveEntry[] = [
  { id: "e1", name: "one.bin", kind: "file", category: "other", sizeBytes: 10, modifiedAt: null, starred: false },
  { id: "e2", name: "two.bin", kind: "file", category: "other", sizeBytes: 10, modifiedAt: null, starred: false },
];

function createTransferMock(enqueueImpl: TransferPort["enqueueDownload"]): TransferPort {
  return {
    async getSnapshot({ expectedSessionId }) {
      return { sessionId: expectedSessionId, revision: 1, tasks: [] };
    },
    subscribe({ expectedSessionId, onEvent }) {
      onEvent({ kind: "snapshot", sessionId: expectedSessionId, revision: 1, tasks: [] });
      return () => undefined;
    },
    async prepareDestination() {
      return { destinationGrant: "g1", destinationLabel: "下载" };
    },
    async pickDestination() {
      return { cancelled: true };
    },
    enqueueDownload: enqueueImpl,
    async controlTask() { throw new Error("not implemented"); },
    async removeRecords() { throw new Error("not implemented"); },
    async reveal() { throw new Error("not implemented"); },
  };
}

describe("FB-06 download confirm acknowledgement and UX-01 rollback", () => {
  it("calls onEnqueued once at confirm, clears selection optimistically, and restores it with a T3 error on full rejection", async () => {
    const pending = deferred<Awaited<ReturnType<TransferPort["enqueueDownload"]>>>();
    const transferPort = createTransferMock(vi.fn(() => pending.promise));
    const onAcknowledge = vi.fn();
    const onEnqueuedNotice = vi.fn();

    function RollbackHarness() {
      const activeRef = useRef<string | null>("s1");
      const [page, setPage] = useState<AppRoute>("files");
      const [selection, setSelection] = useState<string[]>(entries.map((entry) => entry.id));
      const hub = useTransferHub({
        sessionId: "s1",
        activeSessionIdRef: activeRef,
        transferPort,
        canDownload: true,
        canUpload: false,
        canListCloud: false,
        cloudSnapshot: null,
        askBeforeDownload: false,
        openSegment: () => setPage("transfers"),
        setContentRevision: vi.fn(),
        onEnqueuedNotice,
      });
      return (
        <div>
          <span data-testid="selection">{selection.join(",")}</span>
          <span data-testid="page">{page}</span>
          <FeedbackRegion id="app" />
          <button
            type="button"
            onClick={() => hub.handleDownload(entries, () => {
              onAcknowledge();
              const previous = selection;
              setSelection([]);
              return () => setSelection(previous);
            })}
          >
            dl
          </button>
        </div>
      );
    }

    render(<FeedbackProvider dismissLabel="关闭"><RollbackHarness /></FeedbackProvider>);

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "dl" }));
    });
    await waitFor(() => expect(transferPort.enqueueDownload).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(onAcknowledge).toHaveBeenCalledTimes(1));
    // UX-01: selection clears before the backend answers.
    expect(screen.getByTestId("selection")).toBeEmptyDOMElement();
    expect(document.querySelector(".mp-inline-notice")).toBeNull();

    await act(async () => {
      pending.resolve({
        acceptedTransferIds: [],
        partialFailures: [
          { entryId: "e1", name: "one.bin", code: "drive_not_found" },
          { entryId: "e2", name: "two.bin", code: "drive_not_found" },
        ],
        snapshot: snapshot(1),
      });
    });

    await waitFor(() => expect(screen.getByTestId("selection")).toHaveTextContent("e1,e2"));
    expect(onAcknowledge).toHaveBeenCalledTimes(1);
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("one.bin");
    expect(alert).toHaveClass("mp-inline-notice", "mp-inline-notice--error");
    expect(alert.querySelector(".mp-notice-close")).not.toBeNull();
  });
});

function DownloadToastHarness({ transferPort }: { transferPort: TransferPort }) {
  const feedback = useAppFeedback();
  const activeRef = useRef<string | null>("s1");
  const [page, setPage] = useState<AppRoute>("files");
  const [selection, setSelection] = useState<string[]>(entries.map((entry) => entry.id));
  const hub = useTransferHub({
    sessionId: "s1",
    activeSessionIdRef: activeRef,
    transferPort,
    canDownload: true,
    canUpload: false,
    canListCloud: false,
    cloudSnapshot: null,
    askBeforeDownload: false,
    openSegment: () => setPage("transfers"),
    setContentRevision: vi.fn(),
    onEnqueuedNotice: feedback.publishFeedback,
    onWithdrawNotice: feedback.withdrawAppToast,
  });
  return (
    <div className="mp-shell">
      <SelectionActionBar menuLabel="所选项操作" open={selection.length > 0} groups={[]} />
      <span data-testid="selection">{selection.join(",")}</span>
      <span data-testid="page">{page}</span>
      <FeedbackRegion id="app" />
      {feedback.appToast ? (
        <Toast
          key={feedback.appToast.key}
          message={feedback.appToast.message}
          icon={feedback.appToast.icon}
          action={feedback.appToast.action}
          renewal={feedback.appToast.renewal}
          onDone={feedback.dismissAppToast}
        />
      ) : null}
      <button
        type="button"
        onClick={() => hub.startDownload(entries, undefined, () => {
          const previous = selection;
          setSelection([]);
          return () => setSelection(previous);
        })}
      >
        dl
      </button>
    </div>
  );
}

async function startAndShowOptimisticToast(transferPort: TransferPort) {
  render(<FeedbackProvider dismissLabel="关闭"><DownloadToastHarness transferPort={transferPort} /></FeedbackProvider>);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "dl" })); });
  await act(async () => { await Promise.resolve(); });
  expect(screen.getByTestId("selection")).toBeEmptyDOMElement();
  act(() => { vi.advanceTimersByTime(0); });
  act(() => { vi.advanceTimersByTime(154); });
  expect(screen.getByText("已将 2 项加入下载队列")).toBeInTheDocument();
}

describe("UX-01 rollback withdraws the optimistic enqueue toast", () => {
  it("full rejection removes the success toast and shows the T3 error", async () => {
    vi.useFakeTimers();
    const pending = deferred<Awaited<ReturnType<TransferPort["enqueueDownload"]>>>();
    const transferPort = createTransferMock(vi.fn(() => pending.promise));
    await startAndShowOptimisticToast(transferPort);

    await act(async () => {
      pending.resolve({
        acceptedTransferIds: [],
        partialFailures: [
          { entryId: "e1", name: "one.bin", code: "drive_not_found" },
          { entryId: "e2", name: "two.bin", code: "drive_not_found" },
        ],
        snapshot: snapshot(1),
      });
    });
    await act(async () => { await Promise.resolve(); });

    expect(screen.queryByText("已将 2 项加入下载队列")).toBeNull();
    expect(document.querySelector(".mp-toast")).toBeNull();
    expect(screen.getByTestId("selection")).toHaveTextContent("e1,e2");
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("one.bin");
    expect(alert).toHaveClass("mp-inline-notice", "mp-inline-notice--error");
  });

  it("LC-24a keeps the selection cleared and shows only the existing-files result when all files are skipped", async () => {
    vi.useFakeTimers();
    const pending = deferred<Awaited<ReturnType<TransferPort["enqueueDownload"]>>>();
    const transferPort = createTransferMock(vi.fn(() => pending.promise));
    render(<FeedbackProvider dismissLabel="关闭"><DownloadToastHarness transferPort={transferPort} /></FeedbackProvider>);
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "dl" })); });
    expect(screen.getByTestId("selection")).toBeEmptyDOMElement();

    await act(async () => pending.resolve({
      acceptedTransferIds: [], partialFailures: [], snapshot: snapshot(1), skippedExistingCount: 2,
    }));

    expect(screen.getByTestId("selection")).toBeEmptyDOMElement();
    expect(document.querySelector(".mp-selection-bar")).toHaveAttribute("data-open", "false");
    act(() => { vi.advanceTimersByTime(154); });
    expect(screen.getByText("本地已存在的文件将不会被重新下载")).toBeInTheDocument();
    expect(document.querySelectorAll(".mp-toast")).toHaveLength(1);
    expect(screen.queryByText("已将 2 项加入下载队列")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("enqueue failure removes the success toast and shows the T3 error", async () => {
    vi.useFakeTimers();
    const pending = deferred<Awaited<ReturnType<TransferPort["enqueueDownload"]>>>();
    const transferPort = createTransferMock(vi.fn(() => pending.promise));
    await startAndShowOptimisticToast(transferPort);

    await act(async () => {
      pending.reject({ code: "ipc_failed", messageKey: "ipc.failed", retry: "manual" });
    });
    await act(async () => { await Promise.resolve(); });

    expect(screen.queryByText("已将 2 项加入下载队列")).toBeNull();
    expect(document.querySelector(".mp-toast")).toBeNull();
    expect(screen.getByTestId("selection")).toHaveTextContent("e1,e2");
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("暂时无法与桌面应用通信，请重试。");
    expect(alert).toHaveClass("mp-inline-notice", "mp-inline-notice--error");
  });

  it("partial failure keeps the success toast and shows the partial T3 error", async () => {
    vi.useFakeTimers();
    const pending = deferred<Awaited<ReturnType<TransferPort["enqueueDownload"]>>>();
    const transferPort = createTransferMock(vi.fn(() => pending.promise));
    await startAndShowOptimisticToast(transferPort);

    await act(async () => {
      pending.resolve({
        acceptedTransferIds: ["t1"],
        partialFailures: [{ entryId: "e2", name: "two.bin", code: "drive_not_found" }],
        snapshot: snapshot(1, { ...task("queued"), transferId: "t1", sourceEntryId: "e1", name: "one.bin" }),
      });
    });
    await act(async () => { await Promise.resolve(); });

    expect(screen.getByText("已将 2 项加入下载队列")).toBeInTheDocument();
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("two.bin");
    expect(alert).toHaveClass("mp-inline-notice", "mp-inline-notice--error");
  });
});

function WithdrawHarness({ onFirstDone }: { onFirstDone?: () => void }) {
  const feedback = useAppFeedback();
  const keys = useRef<number[]>([]);
  return (
    <div className="mp-shell">
      <SelectionActionBar menuLabel="所选项操作" open groups={[]} />
      {feedback.appToast ? (
        <Toast
          key={feedback.appToast.key}
          message={feedback.appToast.message}
          icon={feedback.appToast.icon}
          onDone={feedback.dismissAppToast}
        />
      ) : null}
      <button type="button" onClick={() => { keys.current.push(feedback.publishFeedback("alpha-toast", "check", undefined, onFirstDone)); }}>first</button>
      <button type="button" onClick={() => { keys.current.push(feedback.publishFeedback("beta-toast", "check")); }}>second</button>
      <button type="button" onClick={() => { feedback.withdrawAppToast(keys.current[0]!); }}>withdraw-first</button>
    </div>
  );
}

describe("useAppFeedback.withdrawAppToast", () => {
  it("cancels a pending toast without calling its onDone", () => {
    vi.useFakeTimers();
    const onFirstDone = vi.fn();
    render(<WithdrawHarness onFirstDone={onFirstDone} />);
    fireEvent.click(screen.getByRole("button", { name: "first" }));
    fireEvent.click(screen.getByRole("button", { name: "withdraw-first" }));
    act(() => { vi.advanceTimersByTime(0); });
    expect(screen.queryByText("alpha-toast")).toBeNull();
    act(() => { vi.advanceTimersByTime(500); });
    expect(screen.queryByText("alpha-toast")).toBeNull();
    expect(onFirstDone).not.toHaveBeenCalled();
  });

  it("leaves a newer toast untouched when the withdrawn key does not match", () => {
    vi.useFakeTimers();
    render(<WithdrawHarness />);
    fireEvent.click(screen.getByRole("button", { name: "first" }));
    act(() => { vi.advanceTimersByTime(0); });
    expect(screen.getByText("alpha-toast")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "second" }));
    act(() => { vi.advanceTimersByTime(0); });
    expect(screen.getByText("beta-toast")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "withdraw-first" }));
    expect(screen.getByText("beta-toast")).toBeInTheDocument();
    expect(screen.queryByText("alpha-toast")).toBeNull();
  });
});
