import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion } from "../../src/components/feedback";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import type { TarPackResult } from "../../src/domain/cloud";
import { zhCN } from "../../src/locales/zh-CN";
import { expectStepsAside } from "./helpers/stepsAside";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const folderEntry: DriveEntry = {
  id: "one",
  name: "旅行照片",
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: null,
  starred: false,
};

const port: DrivePort = {
  listDirectory: async () => ({ items: [folderEntry], nextCursor: null }),
};

describe("LC-125 R2 tar pack steps aside", () => {
  it("lc125_tar_steps_aside", async () => {
    const def = deferred<TarPackResult>();
    const createTarPack = vi.fn().mockReturnValue(def.promise);

    render(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <FilesPage
          sessionId="s1"
          drivePort={port}
          rootResetSignal={0}
          onSessionChanged={vi.fn()}
          createTarPack={createTarPack}
        />
      </FeedbackProvider>,
    );

    const row = await screen.findByRole("option", { name: /旅行照片/ });
    fireEvent.click(row);
    fireEvent.click(screen.getByRole("button", { name: zhCN.files.tarPack }));
    const dialog = screen.getByRole("dialog", { name: zhCN.files.tarDialogTitle });
    const input = within(dialog).getByRole("textbox");
    fireEvent.change(input, { target: { value: "我的归档" } });
    const confirmBtn = within(dialog).getByRole("button", { name: zhCN.files.tarConfirm });

    await expectStepsAside({
      confirm: () => {
        fireEvent.click(confirmBtn);
        fireEvent.click(confirmBtn);
      },
      expectSteppedAside: () => {
        expect(createTarPack).toHaveBeenCalledTimes(1);
        expect(row).toHaveTextContent(zhCN.files.tarRunning.pack);
      },
      fail: () => {
        def.reject({ code: "cloud.provider_failed", messageKey: "cloud.provider_failed", retry: "manual" });
      },
      expectAfterFailure: () => {
        expect(row).not.toHaveTextContent(zhCN.files.tarRunning.pack);
        expect(screen.getByText("没有打包「我的归档」：云端下载服务暂时不可用，请稍后重试。")).toBeTruthy();
        expect(screen.getByText(zhCN.shell.app.view)).toBeTruthy();
      },
    });

    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    const reopened = await screen.findByRole("dialog", { name: zhCN.files.tarDialogTitle });
    expect(within(reopened).getByRole("textbox")).toHaveValue("我的归档");
    expect(within(reopened).getByText("云端下载服务暂时不可用，请稍后重试。")).toBeVisible();
  });

  it("lc125_tar_unknown_outcome_keeps_request_id", async () => {
    const firstDef = deferred<TarPackResult>();
    const createTarPack = vi.fn()
      .mockReturnValueOnce(firstDef.promise)
      .mockResolvedValueOnce({
        operationId: "tar-op-2",
        state: "pending",
        replayed: false,
        errorCode: null,
        convertedIds: ["one"],
        stoppedId: null,
      });

    render(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <FilesPage
          sessionId="s1"
          drivePort={port}
          rootResetSignal={0}
          onSessionChanged={vi.fn()}
          createTarPack={createTarPack}
        />
      </FeedbackProvider>,
    );

    const row = await screen.findByRole("option", { name: /旅行照片/ });
    fireEvent.click(row);
    fireEvent.click(screen.getByRole("button", { name: zhCN.files.tarPack }));
    const dialog = screen.getByRole("dialog", { name: zhCN.files.tarDialogTitle });
    fireEvent.change(within(dialog).getByRole("textbox"), { target: { value: "未知测试" } });
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.files.tarConfirm }));

    await waitFor(() => expect(createTarPack).toHaveBeenCalledTimes(1));
    const firstRequestId = createTarPack.mock.calls[0]?.[0].requestId;

    firstDef.reject({ code: "outcome_unknown", messageKey: "drive.outcome_unknown", retry: "manual" });
    await waitFor(() => expect(screen.getByText(zhCN.shell.app.view)).toBeTruthy());

    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    const reopened = await screen.findByRole("dialog", { name: zhCN.files.tarDialogTitle });
    expect(within(reopened).getByRole("textbox")).toHaveValue("未知测试");
    fireEvent.click(within(reopened).getByRole("button", { name: zhCN.files.tarConfirm }));
    await waitFor(() => expect(createTarPack).toHaveBeenCalledTimes(2));
    expect(createTarPack.mock.calls[1]?.[0].requestId).toBe(firstRequestId);
  });
});
