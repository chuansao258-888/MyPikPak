import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ExternalSharePage } from "../../src/features/shares";
import type { ResolveShare } from "../../src/features/shares/state/types";
import { sharePort } from "./share-fixture";

const snapshot: ResolveShare = { status: "ok", snapshot: { titleLabel: null, items: [
  { id: "a", kind: "file", name: "文件 A", sizeBytes: 1024 },
] } };

it("keeps the passcode draft after rejection and resolves without saving", async () => {
  const resolve = vi.fn().mockResolvedValueOnce({ status: "passcode_required" })
    .mockRejectedValueOnce({ code: "passcode_invalid", retry: "manual", messageKey: "share.passcode_invalid" })
    .mockResolvedValueOnce(snapshot);
  const save = vi.fn();
  render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve, save })}
    onBack={vi.fn()} onContentRevision={vi.fn()} />);
  const passcode = await screen.findByLabelText("提取码");
  fireEvent.change(passcode, { target: { value: "1111" } });
  fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
  expect(await screen.findByText("提取码不正确，请重新输入。")).toBeVisible();
  expect(passcode).toHaveValue("1111");
  fireEvent.change(passcode, { target: { value: "2468" } });
  fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
  expect(await screen.findByRole("button", { name: /文件 A/ })).toBeVisible();
  expect(save).not.toHaveBeenCalled();
});

for (const [reason, title] of [["expired", "分享已过期"], ["revoked", "分享已撤销"], ["not_found", "分享不存在"]]) {
  it(`displays ${reason} with no save action`, async () => {
    const resolve = vi.fn().mockResolvedValue({ status: "unavailable", reason });
    const save = vi.fn();
    render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve, save })}
      onBack={vi.fn()} onContentRevision={vi.fn()} />);
    expect(await screen.findByRole("heading", { name: title })).toBeVisible();
    expect(screen.queryByRole("button", { name: "保存到网盘" })).not.toBeInTheDocument();
    expect(save).not.toHaveBeenCalled();
  });
}

it("publishes external-save success with a 查看 action instead of owning a page-local toast", async () => {
  const save = vi.fn(async () => ({
    results: [{ entryId: "a", name: "文件 A", outcome: "succeeded" as const }], savedCount: 1, targetPathLabel: "我的云盘",
  }));
  const publish = vi.fn();
  render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} onPublishFeedback={publish} />);
  fireEvent.click(await screen.findByRole("button", { name: /文件 A/ }));
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "我的云盘" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  await waitFor(() => expect(publish).toHaveBeenCalledExactlyOnceWith("已保存到网盘", expect.objectContaining({ label: "查看" })));
  expect(document.querySelector(".mp-toast")).toBeNull();
});

it("LC-26 displays own-share message without blaming the target folder when saving own share", async () => {
  const save = vi.fn().mockRejectedValue({ code: "share_restore_own", messageKey: "share.restore_own", retry: "none" });
  render(<ExternalSharePage shareCode="OWN-1" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: /文件 A/ }));
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "我的云盘" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  expect(await screen.findByText("这是你自己的分享，文件已在你的云盘中。")).toBeVisible();
});
