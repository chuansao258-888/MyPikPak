import { act, render, screen } from "@testing-library/react";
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
  return {
    sessionControl,
    post: async (next: Parameters<typeof projection>[0]) => {
      await act(async () => { projection(next); });
    },
  };
}

describe("WIN-1a window split", () => {
  it("win_1a_login_window_mounts_no_workspace_ports", async () => {
    const listPins = vi.fn(async () => []);
    const listDirectory = vi.fn(async () => ({ items: [], nextCursor: null }));
    const getSecuritySummary = vi.fn();
    const subscribeCloud = vi.fn(() => () => {});
    const login = control();

    render(
      <App
        sessionPort={sessionPort}
        drivePort={{ listDirectory, listPins } as never}
        accountPort={{ getSecuritySummary } as never}
        cloudPort={{ subscribe: subscribeCloud } as never}
        canListCloud
        windowLabel="login"
        sessionControl={login.sessionControl}
      />,
    );
    expect(await screen.findByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();

    await login.post({ phase: "authenticated", session });

    // The login window keeps the login surface and never reaches a workspace port.
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "全部文件" })).not.toBeInTheDocument();
    expect(listPins).not.toHaveBeenCalled();
    expect(listDirectory).not.toHaveBeenCalled();
    expect(getSecuritySummary).not.toHaveBeenCalled();
    expect(subscribeCloud).not.toHaveBeenCalled();
  });

  it("win_1a_workspace_window_unchanged", async () => {
    const listPins = vi.fn(async () => []);
    const listDirectory = vi.fn(async () => ({ items: [], nextCursor: null }));
    const workspace = control();

    render(
      <App
        sessionPort={sessionPort}
        drivePort={{ listDirectory, listPins } as never}
        windowLabel="workspace"
        sessionControl={workspace.sessionControl}
      />,
    );

    await workspace.post({ phase: "authenticated", session });

    expect(await screen.findByRole("heading", { name: "全部文件" })).toBeInTheDocument();
    expect(listDirectory).toHaveBeenCalled();
    expect(listPins).toHaveBeenCalledWith({ expectedSessionId: "current" });
    expect(screen.queryByRole("button", { name: "使用 Google 登录" })).not.toBeInTheDocument();
  });
});
