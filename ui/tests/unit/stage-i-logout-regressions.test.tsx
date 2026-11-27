import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { TransferTask } from "../../src/features/transfers";
import {
  dialog, logoutButton, openLogoutDialog, queuePort, renderApp, silentQueuePort,
  snapOf, tasksFor, waitForFiles,
} from "./stage-i-behavior-helpers";

describe("§2.8 logout three-phase read", () => {
  it("logs out directly when no queue port exists", async () => {
    const { port } = renderApp();
    await waitForFiles();
    fireEvent.click(logoutButton());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1");
  });

  it("logs out directly for an authoritative snapshot with zero active transfers", async () => {
    const { port } = renderApp({ transferPort: queuePort(tasksFor("paused", "completed", "failed")) });
    await waitForFiles();
    expect(screen.getByRole("button", { name: "传输" })).not.toHaveAttribute("aria-description");
    fireEvent.click(logoutButton());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1");
  });

  it("confirms active transfers and rereads the baseline before logging out", async () => {
    const getSnapshot = vi.fn(async ({ expectedSessionId }) => snapOf(tasksFor("queued", "running", "pausing"), expectedSessionId));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("queued", "running", "pausing"), getSnapshot) });
    await waitForFiles();
    const confirmation = await openLogoutDialog();
    expect(within(confirmation).getByText("退出后将暂停 3 个本地传输。云下载任务不受影响。")).toBeInTheDocument();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
    expect(getSnapshot).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "session-1" });
  });

  it("blocks the no-snapshot window for 1s and falls back to the T4 unknown dialog", async () => {
    const getSnapshot = vi.fn(() => new Promise<never>(() => undefined));
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    expect(logoutButton()).toBeDisabled();
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => { vi.advanceTimersByTime(999); });
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => { vi.advanceTimersByTime(1); });
    const unknown = dialog();
    expect(within(unknown).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(within(unknown).getByText("无法确认本地传输状态。退出后本地传输可能会中断。")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();

    // T4 "仍要退出" performs a fresh bounded read; only a failed read exits.
    fireEvent.click(within(unknown).getByRole("button", { name: "仍要退出" }));
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1");
    expect(getSnapshot).toHaveBeenCalledTimes(2);
  });

  it("uses T4 unknown when the snapshot read rejects", async () => {
    const { port } = renderApp({ transferPort: silentQueuePort(vi.fn(async () => { throw new Error("boom"); })) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    const unknown = await screen.findByRole("dialog");
    expect(within(unknown).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("ignores a late snapshot that settles after the 1s timeout", async () => {
    let settle!: (value: ReturnType<typeof snapOf>) => void;
    const getSnapshot = vi.fn(() => new Promise<ReturnType<typeof snapOf>>((resolve) => { settle = resolve; }));
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    await act(async () => { settle(snapOf(tasksFor("queued", "running"))); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("reconfirms when the reread count changed and logs out only after a second confirmation", async () => {
    const reads = [tasksFor("running"), tasksFor("running")];
    let index = 0;
    const getSnapshot = vi.fn(async ({ expectedSessionId }) =>
      snapOf(reads[Math.min(index++, reads.length - 1)]!, expectedSessionId));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("queued", "running", "pausing"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    let confirmation = dialog();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(within(dialog()).getByText("退出后将暂停 1 个本地传输。云下载任务不受影响。")).toBeInTheDocument());
    expect(port.logout).not.toHaveBeenCalled();
    confirmation = dialog();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
  });

  it("moves a normal confirmation to T4 unknown when its required reread times out", async () => {
    const getSnapshot = vi.fn(() => new Promise<never>(() => undefined));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("running"), getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("moves a normal confirmation to T4 unknown when its required reread rejects", async () => {
    const getSnapshot = vi.fn(async () => { throw new Error("snapshot rejected"); });
    const { port } = renderApp({ transferPort: queuePort(tasksFor("running"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    expect(await within(dialog()).findByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("shows the zero-transfer confirmation when N drops to zero and still requires a confirm", async () => {
    const reads = [[] as TransferTask[], [] as TransferTask[]];
    let index = 0;
    const getSnapshot = vi.fn(async ({ expectedSessionId }) =>
      snapOf(reads[Math.min(index++, reads.length - 1)]!, expectedSessionId));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("running"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(within(dialog()).getByText("本地传输已结束，确认退出登录？")).toBeInTheDocument());
    expect(port.logout).not.toHaveBeenCalled();
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
  });

  it("returns from T4 unknown to the normal confirmation when the fresh read succeeds", async () => {
    let call = 0;
    const getSnapshot = vi.fn(({ expectedSessionId }) => {
      call += 1;
      if (call === 1) return new Promise<never>(() => undefined);
      return Promise.resolve(snapOf(tasksFor("running", "queued"), expectedSessionId));
    });
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    fireEvent.click(within(dialog()).getByRole("button", { name: "仍要退出" }));
    await act(async () => { await Promise.resolve(); });
    expect(within(dialog()).getByText("退出后将暂停 2 个本地传输。云下载任务不受影响。")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("logs out once after the unknown retry read rejects", async () => {
    const getSnapshot = vi.fn(async () => { throw new Error("snapshot rejected"); });
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    const unknown = await screen.findByRole("dialog");
    expect(within(unknown).getByText("本地传输状态未知")).toBeInTheDocument();
    fireEvent.click(within(dialog()).getByRole("button", { name: "仍要退出" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
    expect(getSnapshot).toHaveBeenCalledTimes(2);
  });

  it("drops a late read and clears a stale confirmation after a session switch", async () => {
    let settle!: (value: ReturnType<typeof snapOf>) => void;
    const getSnapshot = vi.fn(() => new Promise<ReturnType<typeof snapOf>>((resolve) => { settle = resolve; }));
    const { control, port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    control.post({ phase: "authenticated", session: { sessionId: "session-2", accountLabel: "账号 B" } });
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => { settle(snapOf(tasksFor("queued"), "session-1")); });
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("clears a stale confirmation when the session switches under the dialog", async () => {
    const { control, port } = renderApp({ transferPort: queuePort(tasksFor("running")) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    expect(within(dialog()).getByText("退出后将暂停 1 个本地传输。云下载任务不受影响。")).toBeInTheDocument();
    control.post({ phase: "authenticated", session: { sessionId: "session-2", accountLabel: "账号 B" } });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("cancels without logging out and reads only once on a double confirm", async () => {
    let settle!: (value: ReturnType<typeof snapOf>) => void;
    const getSnapshot = vi.fn(() => new Promise<ReturnType<typeof snapOf>>((resolve) => { settle = resolve; }));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("queued", "running", "pausing"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "取消" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).not.toHaveBeenCalled();

    fireEvent.click(logoutButton());
    const confirmation = dialog();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    expect(getSnapshot).toHaveBeenCalledTimes(1);
    expect(port.logout).not.toHaveBeenCalled();
    await act(async () => { settle(snapOf(tasksFor("queued", "running", "pausing"))); });
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
  });
});


