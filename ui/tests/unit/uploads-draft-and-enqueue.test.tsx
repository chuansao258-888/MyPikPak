import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import type { UploadCandidate, UploadPort } from "../../src/features/uploads";
import { port } from "./transfer-fixture";

const session = { sessionId: "session-1", accountLabel: "Synthetic" };

const source = (id: string, title: string, count = 1): UploadCandidate => ({
  sourceGrantId: id, kind: count === 1 ? "file" : "directory", displayName: title,
  relativeDir: "", fileCount: count, totalBytes: count * 128, emptyDirectoryCount: count === 1 ? 0 : 1,
});

function workspace(uploadPort?: UploadPort) {
  let publish!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  const sessionControl = {
    attach: vi.fn((callback: typeof publish) => { publish = callback; return () => undefined; }),
    retryLogout: vi.fn(),
  };
  const view = render(<App
    sessionPort={{ startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }}
    sessionControl={sessionControl} windowLabel="workspace" uploadPort={uploadPort}
    drivePort={{
      listDirectory: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
      listFolders: vi.fn().mockResolvedValue({ items: [{
        id: "folder-1", name: "会议纪要", category: "folder", kind: "folder", sizeBytes: null, modifiedAt: null,
      }], nextCursor: null }),
    }}
    transferPort={port()} />);
  act(() => publish({ phase: "authenticated", session }));
  return view;
}

it("retains drafts on picker cancellation, dedupes only grant IDs, and submits the changed target", async () => {
  const picks = vi.fn()
    .mockResolvedValueOnce({ cancelled: false, candidates: [source("a", "同名.pdf"), source("b", "同名.pdf")] })
    .mockResolvedValueOnce({ cancelled: true, candidates: [] })
    .mockResolvedValueOnce({ cancelled: false, candidates: [source("a", "同名.pdf"), source("c", "目录", 2)] });
  const enqueue = vi.fn().mockResolvedValue({
    requestId: "request", acceptedCount: 1, rejectedCount: 1, expandedFileCount: 3, emptyDirectoryCount: 1,
    items: [
      { candidate: source("b", "同名.pdf"), uploadId: "upload-1", errorCode: null, emptyDirectory: false },
      { candidate: source("c", "failed.txt"), uploadId: null, errorCode: "source_unreadable", emptyDirectory: false },
    ],
  });
  workspace({ pickUploadSources: picks, enqueueUpload: enqueue });
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: /^上传$/ }));
  await user.click(screen.getByRole("menuitem", { name: /^上传文件$/ }));
  const confirm = () => screen.getByRole("dialog", { name: "确认上传" });
  expect(await screen.findByText(/已选择 2 项 \/ 展开 2 个文件/)).toBeVisible();
  expect(within(confirm()).getAllByText("同名.pdf")).toHaveLength(2);
  await user.click(within(confirm()).getByRole("button", { name: /^添加文件$/ }));
  expect(within(confirm()).getAllByText("同名.pdf")).toHaveLength(2);
  await user.click(within(confirm()).getByRole("button", { name: "添加文件夹" }));
  expect(await screen.findByText(/已选择 3 项 \/ 展开 4 个文件/)).toBeVisible();
  expect(within(confirm()).getAllByText("同名.pdf")).toHaveLength(2);
  await user.click(within(confirm()).getAllByRole("button", { name: "移除 同名.pdf" })[0]!);
  await user.click(within(confirm()).getByRole("button", { name: "更改" }));
  const picker = await screen.findByRole("dialog", { name: "选择上传位置" });
  await user.click(await within(picker).findByText("会议纪要"));
  await user.click(within(picker).getByRole("button", { name: "上传到此处" }));
  expect(await screen.findByText("云盘 / 会议纪要")).toBeVisible();
  expect(enqueue).not.toHaveBeenCalled();
  await user.click(within(confirm()).getByRole("button", { name: "开始上传 3 个文件" }));
  expect(enqueue).toHaveBeenCalledExactlyOnceWith({
    expectedSessionId: session.sessionId, requestId: expect.any(String), targetFolderId: "folder-1", sourceGrantIds: ["b", "c"],
  });
  expect(screen.queryByRole("heading", { name: "传输" })).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "传输" }));
  // The shell of the page draws the heading first and the loaded page replaces it: look it up anew.
  await waitFor(() => expect(screen.getByRole("heading", { name: "传输" })).toBeVisible());
  await user.click(await screen.findByRole("button", { name: "本地上传" }));
  expect(screen.getByRole("button", { name: "本地上传" })).toHaveAttribute("aria-pressed", "true");
  // LC-125: what was refused stands in a notice; 「查看」 brings the dialog back with it.
  await user.click(within(screen.getByText("已接纳 1 项，1 项没能加入上传").closest<HTMLElement>(".mp-inline-notice, .mp-feedback, [role]")!).getByRole("button", { name: "查看" }));
  expect(within(await screen.findByRole("dialog", { name: "确认上传" })).getByText(/failed\.txt/)).toBeVisible();
});

it("cancels a draft without admission and hides entry when the capability is absent", async () => {
  const enqueue = vi.fn();
  const view = workspace({
    pickUploadSources: vi.fn().mockResolvedValue({ cancelled: false, candidates: [source("a", "单项.pdf")] }),
    enqueueUpload: enqueue,
  });
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: /^上传$/ }));
  await user.keyboard("{Enter}");
  const dialog = await screen.findByRole("dialog", { name: "确认上传" });
  await user.click(within(dialog).getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("dialog", { name: "确认上传" })).toBeNull();
  expect(enqueue).not.toHaveBeenCalled();
  view.unmount();
  workspace();
  expect(screen.queryByRole("button", { name: /^上传$/ })).toBeNull();
});
