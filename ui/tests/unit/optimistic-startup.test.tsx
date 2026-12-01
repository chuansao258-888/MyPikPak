import { act, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../../src/app/App";
import type { SessionControl, SessionProjection } from "../../src/app/hooks/useSessionLifecycle";
import type { SessionPort } from "../../src/features/login";
import type { DrivePort } from "../../src/features/files";
import type { AccountPort } from "../../src/features/account";
import type { CloudPort } from "../../src/features/cloud-downloads";
import { zhCN } from "../../src/locales/zh-CN";

function createHarness() {
  let emitProjection: ((projection: SessionProjection) => void) | undefined;
  const sessionPort: SessionPort = {
    startLogin: vi.fn(),
    submitLoginCode: vi.fn(),
    cancelLogin: vi.fn(),
    logout: vi.fn().mockResolvedValue(undefined),
  };
  const sessionControl: SessionControl = {
    attach(onProjection) {
      emitProjection = onProjection;
      onProjection({
        phase: "restoring",
        session: { sessionId: "s-restore", accountLabel: "测试用户" },
        restoreRetrying: false,
      });
      return () => {
        emitProjection = undefined;
      };
    },
    retryLogout: vi.fn().mockResolvedValue(undefined),
  };
  const drivePort: DrivePort = {
    listDirectory: vi.fn().mockResolvedValue({ entries: [], nextCursor: null }),
    getEntry: vi.fn(),
  };
  const accountPort: AccountPort = {
    getSecuritySummary: vi.fn().mockResolvedValue({
      accountLabel: "测试用户",
      tierLabel: "Free",
      passwordSet: true,
      phoneMasked: null,
      emailMasked: null,
      facebookLabel: null,
      integrations: { webdav: false, mcp: false, thirdPartyApps: 0, personalAccessTokens: 0 },
      quota: { storage: { usedBytes: 1024, totalBytes: 2048 }, cloudDownload: null, offlineSpace: null, traffic: null },
      summaryAvailable: true,
    }),
  };
  const cloudPort: CloudPort = {
    pickTorrent: vi.fn(),
    precheck: vi.fn(),
    createTasks: vi.fn(),
    listTasks: vi.fn().mockResolvedValue({ tasks: [], tarTasks: [], nextPollMs: 15000 }),
    reconcileSubmission: vi.fn(),
    removeTask: vi.fn(),
    subscribe: vi.fn(() => () => {}),
    setPolling: vi.fn().mockResolvedValue(undefined),
    readClipboardMagnet: vi.fn(),
  };
  return {
    sessionPort,
    sessionControl,
    drivePort,
    accountPort,
    cloudPort,
    emit: (projection: SessionProjection) => emitProjection?.(projection),
  };
}

describe("PERF-F12 optimistic startup UI", () => {
  it("shows workspace and '正在恢复登录…' in account card during Restoring, disables network actions, and updates on retry/authenticated", async () => {
    const h = createHarness();
    render(
      <App
        windowLabel="workspace"
        sessionPort={h.sessionPort}
        sessionControl={h.sessionControl}
        drivePort={h.drivePort}
        accountPort={h.accountPort}
        cloudPort={h.cloudPort}
        canCreateCloud
        canListCloud
        canDownload
      />,
    );

    // Account card shows restoring status
    const status = await screen.findByRole("status");
    expect(status).toHaveTextContent(zhCN.account.restoringSession);

    // Network actions are disabled during Restoring and no account/cloud remote fetch fires
    const cloudBtn = screen.getByRole("button", { name: zhCN.cloud.entry });
    expect(cloudBtn).toBeDisabled();
    expect(cloudBtn).toHaveAttribute("title", zhCN.account.restoringSession);
    expect(h.accountPort.getSecuritySummary).not.toHaveBeenCalled();
    expect(h.cloudPort.subscribe).not.toHaveBeenCalled();

    // Network failure -> stays in Restoring with retry indicator
    act(() => {
      h.emit({
        phase: "restoring",
        session: { sessionId: "s-restore", accountLabel: "测试用户" },
        restoreRetrying: true,
      });
    });
    expect(await screen.findByRole("status")).toHaveTextContent(zhCN.account.restoringSessionRetrying);
    expect(cloudBtn).toBeDisabled();

    // Refresh success -> Authenticated: status clears, network actions enable, summary/cloud fetch
    act(() => {
      h.emit({
        phase: "authenticated",
        session: { sessionId: "s-restore", accountLabel: "测试用户" },
        restoreRetrying: false,
      });
    });
    await waitFor(() => {
      expect(screen.queryByText(zhCN.account.restoringSession)).not.toBeInTheDocument();
      expect(screen.queryByText(zhCN.account.restoringSessionRetrying)).not.toBeInTheDocument();
      expect(cloudBtn).toBeEnabled();
    });
    await waitFor(() => {
      expect(h.accountPort.getSecuritySummary).toHaveBeenCalledTimes(1);
      expect(h.cloudPort.subscribe).toHaveBeenCalled();
    });
  });
});
