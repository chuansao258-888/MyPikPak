import { act, render, renderHook, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { CloseRequest, WindowClosePort } from "../../src/domain/windowClose";
import { useCloseGuard } from "../../src/app/hooks/useCloseGuard";
import { useLocalTransferCount } from "../../src/app/hooks/useLocalTransferCount";
import type { LocalTransferCountResult } from "../../src/app/hooks/useLocalTransferCount";
import { useLogoutGuard } from "../../src/app/hooks/useLogoutGuard";
import type { TransferPort, UploadFolderJobsPort } from "../../src/features/transfers";

function setup(reads: LocalTransferCountResult[] = [{ kind: "ok", count: 2 }]) {
  let listener: ((request: CloseRequest) => void) | undefined;
  const calls = { ack: [] as number[], confirm: [] as number[], cancel: [] as number[] };
  const port: WindowClosePort = {
    subscribe: vi.fn((onRequest) => { listener = onRequest; return () => { listener = undefined; }; }),
    ack: vi.fn(async (generation) => { calls.ack.push(generation); }),
    confirm: vi.fn(async (generation) => { calls.confirm.push(generation); }),
    cancel: vi.fn(async (generation) => { calls.cancel.push(generation); }),
  };
  const activeSessionIdRef = { current: "session-a" };
  const cancelLogout = vi.fn();
  const readLocalTransferCount = vi.fn(async (): Promise<LocalTransferCountResult> => reads.shift() ?? { kind: "ok", count: 0 });
  function Host({ sessionId = "session-a" }: { sessionId?: string }) {
    const guard = useCloseGuard({ sessionId, activeSessionIdRef, windowClosePort: port, readLocalTransferCount, abandonLogout: cancelLogout });
    return guard.closeConfirm ? <div role="dialog">
      <p>{guard.closeConfirm.kind === "unknown" ? "unknown" : `count:${guard.closeConfirm.activeCount}`}</p>
      <button onClick={guard.cancelClose}>取消</button>
      <button disabled={guard.rereading} onClick={guard.confirmClose}>退出</button>
    </div> : null;
  }
  const trigger = (generation: number, activeCount: number) => act(() => listener?.({ generation, activeCount }));
  return { port, calls, activeSessionIdRef, cancelLogout, readLocalTransferCount, Host, trigger };
}

describe("useCloseGuard", () => {
  it("acks and opens once, replaces logout, and cancels", async () => {
    const s = setup();
    render(<s.Host />);
    s.trigger(1, 2);
    expect(s.calls.ack).toEqual([1]);
    expect(s.cancelLogout).toHaveBeenCalledOnce();
    expect(screen.getByText("count:2")).toBeInTheDocument();
    s.trigger(1, 2);
    expect(screen.getAllByText("count:2")).toHaveLength(1);
    await userEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(s.calls.cancel).toEqual([1]);
  });

  it("requires a fresh click for a changed positive count and confirms zero", async () => {
    const s = setup([{ kind: "ok", count: 3 }, { kind: "ok", count: 0 }]);
    render(<s.Host />);
    s.trigger(2, 2);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(screen.getByText("count:3")).toBeInTheDocument();
    expect(s.calls.confirm).toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(s.calls.confirm).toEqual([2]);
  });

  it("confirms once when the count is unchanged", async () => {
    const s = setup([{ kind: "ok", count: 2 }]);
    render(<s.Host />);
    s.trigger(7, 2);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(s.calls.confirm).toEqual([7]);
  });

  it("shows unknown on read failure and confirms on the next click", async () => {
    const s = setup([{ kind: "timeout" }]);
    render(<s.Host />);
    s.trigger(3, 1);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(screen.getByText("unknown")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(s.calls.confirm).toEqual([3]);
  });

  it("ignores late reads, clears on session change, and handles stale confirmation", async () => {
    let resolve!: (value: LocalTransferCountResult) => void;
    const s = setup();
    s.readLocalTransferCount.mockReturnValueOnce(new Promise((r) => { resolve = r; }));
    const view = render(<s.Host />);
    s.trigger(4, 1);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    s.activeSessionIdRef.current = "session-b";
    view.rerender(<s.Host sessionId="session-b" />);
    resolve({ kind: "ok", count: 1 });
    await act(async () => undefined);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("keeps the dialog after a late result and allows another click", async () => {
    let resolve!: (value: LocalTransferCountResult) => void;
    const s = setup([{ kind: "late" }]);
    s.readLocalTransferCount.mockReturnValueOnce(new Promise((r) => { resolve = r; }));
    render(<s.Host />);
    s.trigger(8, 1);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    resolve({ kind: "late" });
    await act(async () => undefined);
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(s.readLocalTransferCount).toHaveBeenCalledTimes(2);
  });

  it("makes an old read a no-op when a newer generation arrives", async () => {
    let resolve!: (value: LocalTransferCountResult) => void;
    const s = setup();
    s.readLocalTransferCount.mockReturnValueOnce(new Promise((r) => { resolve = r; }));
    render(<s.Host />);
    s.trigger(9, 1);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    s.trigger(10, 4);
    resolve({ kind: "ok", count: 1 });
    await act(async () => undefined);
    expect(screen.getByText("count:4")).toBeInTheDocument();
    expect(s.calls.confirm).toEqual([]);
  });

  it("keeps the dialog unknown after a non-stale confirmation rejection", async () => {
    const s = setup([{ kind: "ok", count: 1 }]);
    (s.port.confirm as ReturnType<typeof vi.fn>).mockRejectedValueOnce({ code: "window_failed" });
    render(<s.Host />);
    s.trigger(11, 1);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(screen.getByText("unknown")).toBeInTheDocument();
  });

  it("does not ack a request for another session", () => {
    const s = setup();
    render(<s.Host />);
    s.activeSessionIdRef.current = "session-b";
    s.trigger(12, 1);
    expect(s.calls.ack).toEqual([]);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("closes silently on stale_request and keeps newer generations", async () => {
    const s = setup([{ kind: "ok", count: 1 }]);
    (s.port.confirm as ReturnType<typeof vi.fn>).mockRejectedValueOnce({ code: "stale_request" });
    render(<s.Host />);
    s.trigger(5, 1);
    await userEvent.click(screen.getByRole("button", { name: "退出" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    s.trigger(6, 4);
    expect(screen.getByText("count:4")).toBeInTheDocument();
  });
});

describe("useLocalTransferCount", () => {
  it("lc70_a_folder_job_counts_once_and_a_finished_or_stopped_one_not", async () => {
    const queue = {
      getSnapshot: async () => ({ sessionId: "session-a", revision: 1, tasks: [{ state: "running" }] }),
    } as unknown as TransferPort;
    const folderJobsPort = {
      getUploadFolders: async () => ({
        jobs: ["running", "waiting", "counting", "paused", "stopped", "done"]
          .map((state) => ({ state, sending: false }))
          // B-R2: paused while its last file is still being sent.
          .concat({ state: "paused", sending: true }),
      }),
    } as unknown as UploadFolderJobsPort;
    const activeSessionIdRef = { current: "session-a" };
    const { result } = renderHook(() =>
      useLocalTransferCount({ activeSessionIdRef, queue, sessionId: "session-a", folderJobsPort }));
    await expect(result.current.readLocalTransferCount()).resolves.toEqual({ kind: "ok", count: 5 });
  });
});

describe("useLogoutGuard with a paused folder", () => {
  it.each([[1, true], [0, false]])("b_r2_logout_asks_for_%i_paused_jobs_that_still_send", (pausedSendingCount, asks) => {
    const logout = vi.fn();
    const activeSessionIdRef = { current: "session-a" };
    const logoutInFlightRef = { current: false };
    const queueSummary = {
      sessionId: "session-a",
      upload: { activeCount: 0, pausedSendingCount, completedCount: 0, failedCount: 0, recent: [] },
    };
    const { result } = renderHook(() => useLogoutGuard({
      sessionId: "session-a", activeSessionIdRef, transferPort: {} as TransferPort, queue: {} as TransferPort,
      transferSnapshotReady: true, queueSummary, readLocalTransferCount: vi.fn(), logoutInFlightRef,
      onPerformLogout: logout,
    }));
    act(() => result.current.requestLogout());
    expect(result.current.logoutConfirm?.count ?? null).toBe(asks ? 1 : null);
    expect(logout).toHaveBeenCalledTimes(asks ? 0 : 1);
  });
});

describe("useLogoutGuard abandon", () => {
  it("abandons an in-flight logout read without logging out", async () => {
    let resolve!: (value: LocalTransferCountResult) => void;
    const readLocalTransferCount = vi.fn(() => new Promise<LocalTransferCountResult>((r) => { resolve = r; }));
    const activeSessionIdRef = { current: "session-a" };
    const logout = vi.fn();
    const logoutInFlightRef = { current: false };
    function Host() {
      const guard = useLogoutGuard({
        sessionId: "session-a", activeSessionIdRef, transferPort: {} as TransferPort, queue: {} as TransferPort,
        transferSnapshotReady: false, queueSummary: null, readLocalTransferCount, logoutInFlightRef,
        onPerformLogout: logout,
      });
      return <>
        <button onClick={() => guard.requestLogout()}>打开退出</button>
        <button onClick={guard.abandonLogout}>放弃退出</button>
        {guard.logoutConfirm ? <div role="dialog">logout</div> : null}
      </>;
    }
    render(<Host />);
    await userEvent.click(screen.getByRole("button", { name: "打开退出" }));
    await userEvent.click(screen.getByRole("button", { name: "放弃退出" }));
    resolve({ kind: "ok", count: 0 });
    await act(async () => undefined);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(logout).not.toHaveBeenCalled();
  });
});
