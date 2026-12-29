import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ExternalSharePage } from "../../src/features/shares";
import type { ResolveShare } from "../../src/features/shares/state/types";
import { sharePort } from "./share-fixture";
import { addStylesheets } from "./stylesheet-helpers";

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

it("lc117 the notice names the folder and opens it", async () => {
  const save = vi.fn(async () => ({
    results: [{ entryId: "a", name: "文件 A", outcome: "succeeded" as const }], savedCount: 1, targetPathLabel: "全部文件", createdIds: ["new-a"], landedFolder: { id: null, name: "全部文件" }, moveFailed: false,
  }));
  const publish = vi.fn();
  const open = vi.fn();
  const back = vi.fn();
  render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={back} onContentRevision={vi.fn()} onOpenFolder={open} onPublishFeedback={publish} />);
  // UI-66: the only item is selected already.
  expect(await screen.findByRole("button", { name: /文件 A/ })).toHaveAttribute("aria-pressed", "true");
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  await waitFor(() => expect(publish).toHaveBeenCalledExactlyOnceWith("已保存到「全部文件」", expect.objectContaining({ label: "查看文件夹" })));
  publish.mock.calls[0]![1].onClick();
  expect(open).toHaveBeenCalledWith(null, "全部文件");
  expect(back).not.toHaveBeenCalled();
  expect(document.querySelector(".mp-toast")).toBeNull();
});

it("lc117 without a landing folder the save notice has no action", async () => {
  const save = vi.fn(async () => ({
    results: [{ entryId: "a", name: "文件 A", outcome: "succeeded" as const }],
    savedCount: 1, targetPathLabel: "全部文件", createdIds: ["new-a"], landedFolder: null, moveFailed: false,
  }));
  const publish = vi.fn();
  render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} onPublishFeedback={publish} />);
  await saveToRoot();
  await waitFor(() => expect(publish).toHaveBeenCalledExactlyOnceWith("已保存到网盘", undefined));
  expect(publish.mock.calls[0]![1]).toBeUndefined();
});

it("LC-26 displays own-share message without blaming the target folder when saving own share", async () => {
  const save = vi.fn().mockRejectedValue({ code: "share_restore_own", messageKey: "share.restore_own", retry: "none" });
  render(<ExternalSharePage shareCode="OWN-1" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />);
  // UI-66: the only item is selected already.
  expect(await screen.findByRole("button", { name: /文件 A/ })).toHaveAttribute("aria-pressed", "true");
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  expect(await screen.findByText("这是你自己的分享，文件已在你的云盘中。")).toBeVisible();
});

it.each([["at once", undefined], ["after the passcode", "2468"]])("UI-66 a share with one single item opens with it selected, %s", async (_name, passcode) => {
  const resolve = vi.fn(async (): Promise<ResolveShare> => snapshot);
  if (passcode) resolve.mockResolvedValueOnce({ status: "passcode_required" });
  render(<ExternalSharePage shareCode="ONE" sessionId="session" port={sharePort({ resolve, save: vi.fn() })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />);
  if (passcode) {
    fireEvent.change(await screen.findByLabelText("提取码"), { target: { value: passcode } });
    fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
  }
  const item = await screen.findByRole("button", { name: /文件 A/ });
  expect(item).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("button", { name: "保存到网盘" })).toBeEnabled();
  fireEvent.click(item);
  expect(screen.getByRole("button", { name: "保存到网盘" })).toBeDisabled();
});

it("UI-66 a share with several items leaves the choice to the user", async () => {
  const two: ResolveShare = { status: "ok", snapshot: { titleLabel: null, items: ["a", "b"].map((id) => ({ id, kind: "file", name: `文件 ${id}`, sizeBytes: 1 })) } };
  render(<ExternalSharePage shareCode="TWO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => two), save: vi.fn() })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />);
  expect(await screen.findByRole("button", { name: /文件 a/ })).toHaveAttribute("aria-pressed", "false");
  expect(screen.getByRole("button", { name: "保存到网盘" })).toBeDisabled();
});

it("UI-66 the notice keeps the distance of the shared notice from the list above it", () => {
  const removeStyles = addStylesheets("components/styles/components/notice-card.css", "features/shares/shares.css");
  document.body.insertAdjacentHTML("beforeend",
    '<ul class="mp-external-items"></ul><div class="mp-notice-card mp-inline-notice"></div>');
  const gap = (selector: string) => getComputedStyle(document.querySelector(selector)!).marginBottom;
  expect(gap(".mp-external-items")).toBe(gap(".mp-inline-notice"));
  expect(gap(".mp-external-items")).toBe("12px");
  document.querySelectorAll(".mp-external-items, .mp-inline-notice").forEach((node) => node.remove());
  removeStyles();
});


async function saveToRoot() {
  fireEvent.click(await screen.findByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
}

function failedAnswer(ids = ["new-a"]) {
  return { results: [{ entryId: "a", name: "文件 A", outcome: "succeeded" as const }], savedCount: 1,
    targetPathLabel: "全部文件", createdIds: ids, landedFolder: { id: "landing", name: "Pack From Shared" }, moveFailed: true };
}

it("lc117 a failed move can be tried again without a second save", async () => {
  const save = vi.fn(async () => failedAnswer());
  const moveAnswer = { results: [{ entryId: "new-a", name: "文件 A", outcome: "succeeded" as const }], targetLabel: "全部文件" };
  let finishMove!: (value: typeof moveAnswer) => void;
  const move = vi.fn(() => new Promise<typeof moveAnswer>((resolve) => { finishMove = resolve; }));
  const publish = vi.fn();
  const open = vi.fn();
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} moveEntries={move} onOpenFolder={open}
    onBack={vi.fn()} onContentRevision={vi.fn()} onPublishFeedback={publish} />);
  await saveToRoot();
  expect(await screen.findByText("已保存到「Pack From Shared」，没能移到「全部文件」")).toBeVisible();
  expect(publish).not.toHaveBeenCalled();
  expect(move).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "再试一次" }));
  await waitFor(() => expect(move).toHaveBeenCalledOnce());
  expect(screen.getByRole("button", { name: "再试一次" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "再试一次" })).toHaveAttribute("aria-busy", "true");
  finishMove(moveAnswer);
  await waitFor(() => expect(publish).toHaveBeenCalledWith("已保存到「全部文件」", expect.any(Object)));
  expect(move).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["new-a"], targetFolderId: null }));
  expect(save).toHaveBeenCalledTimes(1);
  expect(screen.queryByText("已保存到「Pack From Shared」，没能移到「全部文件」")).toBeNull();
  publish.mock.calls[0]![1].onClick();
  expect(open).toHaveBeenCalledWith(null, "全部文件");
});

it("lc117 without new ids there is no second try", async () => {
  const open = vi.fn();
  const moveEntries = vi.fn();
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save: vi.fn(async () => failedAnswer([])) })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} moveEntries={moveEntries} onOpenFolder={open}
    onBack={vi.fn()} onContentRevision={vi.fn()} />);
  await saveToRoot();
  fireEvent.click(await screen.findByRole("button", { name: "查看文件夹" }));
  expect(screen.queryByRole("button", { name: "再试一次" })).toBeNull();
  expect(moveEntries).not.toHaveBeenCalled();
  expect(open).toHaveBeenCalledWith("landing", "Pack From Shared");
});

it("lc117 the notice after a reconcile never goes back", async () => {
  const back = vi.fn();
  const publish = vi.fn();
  const save = vi.fn(async () => ({ ...failedAnswer(), moveFailed: false,
    results: [{ entryId: "a", name: "文件 A", outcome: "unknown" as const, operationId: "receipt" }] }));
  const reconcile = vi.fn(async () => ({ status: "resolved" as const, results: [{ entryId: "a", name: "文件 A", outcome: "succeeded" as const }] }));
  const open = vi.fn();
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save, reconcile })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onOpenFolder={open} onBack={back}
    onContentRevision={vi.fn()} onPublishFeedback={publish} />);
  await saveToRoot();
  fireEvent.click(await screen.findByRole("button", { name: /核对/ }));
  await waitFor(() => expect(publish).toHaveBeenCalled());
  publish.mock.calls[0]![1].onClick();
  expect(open).toHaveBeenCalledWith("landing", "Pack From Shared");
  expect(back).not.toHaveBeenCalled();
});
