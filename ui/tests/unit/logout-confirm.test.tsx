import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { DrivePort } from "../../src/features/files";
import type { SessionPort } from "../../src/features/login";
import type { TransferPort, TransferTask } from "../../src/features/transfers";
import { createSyntheticAccountPort } from "../../preview/scenarios/account";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function createTestPorts(activeTasks: TransferTask[] = []) {
  const logoutSpy = vi.fn(async () => {});
  const sessionPort: SessionPort = {
    async startLogin(_method, callbacks) {
      callbacks.onWaitingBrowser("att-1");
      setTimeout(() => {
        callbacks.onReturnedToApp("att-1");
        callbacks.onResult({
          ok: true,
          attemptId: "att-1",
          session: { sessionId: "s1", accountLabel: "测试账号" },
        });
      }, 0);
      return { attemptId: "att-1" };
    },
    async submitLoginCode() {},
    async cancelLogin() {},
    logout: logoutSpy,
  };
  const drivePort: DrivePort = {
    async listDirectory() {
      return { items: [], nextCursor: null, breadcrumbs: [] };
    },
  };
  const transferPort: TransferPort = {
    async getSnapshot({ expectedSessionId }) {
      return { sessionId: expectedSessionId, revision: 1, tasks: activeTasks };
    },
    subscribe({ expectedSessionId, onEvent }) {
      onEvent({ kind: "snapshot", sessionId: expectedSessionId, revision: 1, tasks: activeTasks });
      return () => {};
    },
    async prepareDestination() {
      return { destinationGrant: "g1", destinationLabel: "下载" };
    },
    async pickDestination() {
      return { cancelled: true };
    },
    async enqueueDownload() {
      throw new Error("not implemented");
    },
    async controlTask() {
      throw new Error("not implemented");
    },
    async removeRecords() {
      throw new Error("not implemented");
    },
    async reveal() {
      throw new Error("not implemented");
    },
  };
  return {
    logoutSpy,
    props: {
      sessionPort,
      drivePort,
      transferPort,
      canDownload: true,
      settingsPort: createSyntheticSettingsPort("default"),
      accountPort: createSyntheticAccountPort("default").port,
    },
  };
}

describe("M7b logout confirmation and 189 main-login flow", () => {
  it("logs out via AccountDialog -> 188 zero-task confirm -> 189 main login page", async () => {
    const { props, logoutSpy } = createTestPorts([]);
    render(<App {...props} />);

    fireEvent.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    await screen.findByRole("heading", { name: "全部文件" });

    expect(screen.queryByRole("button", { name: "退出登录" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /账号与存储空间：/ }));

    const logoutBtn = await screen.findByRole("button", { name: "退出当前账号" });
    fireEvent.click(logoutBtn);
    await screen.findByText("本地传输已结束，确认退出登录？");

    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(logoutSpy).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: /账号与存储空间：/ }));
    fireEvent.click(await screen.findByRole("button", { name: "退出当前账号" }));
    fireEvent.click(await screen.findByRole("button", { name: "退出登录" }));

    await waitFor(() => expect(logoutSpy).toHaveBeenCalledTimes(1));
    // R14: logout lands directly on the main login page, no acknowledgment card.
    expect(await screen.findByRole("heading", { name: "登录" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "已退出 MyPikPak" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "重新登录" })).not.toBeInTheDocument();
  });

  it("shows 333 active transfer warning when local transfers are active", async () => {
    const { props } = createTestPorts([
      {
        transferId: "t1",
        queueKind: "download",
        sourceEntryId: "e1",
        name: "movie.mp4",
        category: "video",
        transferredBytes: 100,
        totalBytes: 1000,
        speedBytesPerSec: 10,
        state: "running",
        destinationLabel: "下载",
        completedAt: null,
        canDeleteLocalFile: false,
      },
    ]);
    render(<App {...props} />);

    fireEvent.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    await screen.findByRole("heading", { name: "全部文件" });

    fireEvent.click(screen.getByRole("button", { name: /账号与存储空间：/ }));
    fireEvent.click(await screen.findByRole("button", { name: "退出当前账号" }));
    await screen.findByText(/退出后将暂停 1 个本地传输/);
  });
});
