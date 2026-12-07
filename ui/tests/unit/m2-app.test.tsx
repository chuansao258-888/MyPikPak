import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";

const session = { sessionId: "current", accountLabel: "Synthetic" };
const sessionPort = { startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() };

function control() {
  let projection!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  const sessionControl = {
    attach: vi.fn((receive: typeof projection) => { projection = receive; return () => {}; }),
    resync: vi.fn<() => Promise<void>>().mockResolvedValue(undefined),
    retryLogout: vi.fn(),
  };
  return { sessionControl, post: (next: Parameters<typeof projection>[0]) => act(() => projection(next)) };
}

describe("M2 formal App", () => {
  it("mounts Browse only in workspace, shows a fresh login toast once and skips cold restoration", async () => {
    const get = vi.fn(async () => ({ items: [], nextCursor: null }));
    const login = control();
    const workspace = control();
    render(<App sessionPort={sessionPort} drivePort={{ listDirectory: get }} windowLabel="login" sessionControl={login.sessionControl} />);
    const recovered = render(<App sessionPort={sessionPort} drivePort={{ listDirectory: get }} windowLabel="workspace" sessionControl={workspace.sessionControl} />);
    login.post({ phase: "authenticated", session });
    workspace.post({ phase: "authenticated", session });
    expect(await screen.findByText("此文件夹为空")).toBeInTheDocument();
    expect(get).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("已登录")).not.toBeInTheDocument();
    recovered.unmount();
    const fresh = control();
    render(<App sessionPort={sessionPort} drivePort={{ listDirectory: get }} windowLabel="workspace" sessionControl={fresh.sessionControl} />);
    fresh.post({ phase: "waiting_browser", session: null });
    fresh.post({ phase: "authenticated", session });
    fresh.post({ phase: "authenticated", session });
    expect(await screen.findAllByText("已登录")).toHaveLength(1);
    expect(document.querySelector(".mp-login-toast")).toBeNull();
    expect(get).toHaveBeenCalledTimes(2);
  });

  it("keeps the workspace after session_changed and shows a failed resync with first page reload", async () => {
    const current = control();
    current.sessionControl.resync.mockRejectedValueOnce(new Error("read failed"));
    const listDirectory = vi.fn()
      .mockRejectedValueOnce({ code: "session_changed", messageKey: "session.changed", retry: "none" })
      .mockResolvedValueOnce({ items: [], nextCursor: null });
    render(<App sessionPort={sessionPort} drivePort={{ listDirectory }} windowLabel="workspace" sessionControl={current.sessionControl} />);
    current.post({ phase: "authenticated", session });
    expect(await screen.findByText("无法读取当前会话，请重试。")).toBeInTheDocument();
    expect(current.sessionControl.resync).toHaveBeenCalledExactlyOnceWith("current");
    await userEvent.click(screen.getByRole("button", { name: "重新载入首屏" }));
    expect(await screen.findByText("此文件夹为空")).toBeInTheDocument();
    expect(listDirectory.mock.calls[1]?.[0].cursor).toBeUndefined();
    expect(sessionPort.logout).not.toHaveBeenCalled();
  });

  it("uses a distinct AppShell transition key when Files changes to Trash", async () => {
    const animate = vi.fn(() => ({ cancel: vi.fn(), finished: new Promise<Animation>(() => undefined) }));
    Object.defineProperty(HTMLElement.prototype, "animate", { configurable: true, writable: true, value: animate });
    const app = control();
    render(<App sessionPort={sessionPort} drivePort={{ listDirectory: vi.fn().mockResolvedValue({ items: [], nextCursor: null }) }}
      trashPort={{ list: vi.fn().mockResolvedValue({ items: [], nextCursor: null, discoveredTotalCount: 0, scopeEpoch: 0 }) }}
      canListTrash windowLabel="workspace" sessionControl={app.sessionControl} />);
    app.post({ phase: "authenticated", session });
    await userEvent.click(await screen.findByRole("button", { name: "回收站" }));
    expect(animate).toHaveBeenCalled();
  });
});
