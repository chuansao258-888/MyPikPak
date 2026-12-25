import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage, type TrashPort } from "../../src/features/trash";

it("refreshes seven-item confirmation after rejection and awaits new consent", async () => {
  const list = vi.fn<TrashPort["list"]>().mockResolvedValue({
    items: [{ id: "a", name: "文档.pdf", kind: "file", category: "doc", sizeBytes: null, purgeAt: null,
      originalParentId: null, originalPathLabel: "根目录", retentionLabel: null }],
    nextCursor: "second", discoveredTotalCount: 7, scopeEpoch: 0,
  });
  const issueConfirmation = vi.fn<NonNullable<TrashPort["issueConfirmation"]>>()
    .mockResolvedValueOnce({ confirmationToken: "one", scope: { kind: "empty_all", discoveredTotalCount: 7, scopeEpoch: 0 } })
    .mockResolvedValueOnce({ confirmationToken: "two", scope: { kind: "empty_all", discoveredTotalCount: 8, scopeEpoch: 1 } });
  const empty = vi.fn<NonNullable<TrashPort["empty"]>>()
    .mockRejectedValueOnce({ code: "confirmation_invalidated", messageKey: "trash.confirmation_invalidated", retry: "none" })
    .mockResolvedValueOnce({ deletedTotalCount: 8, newScopeEpoch: 2 });
  render(<TrashPage sessionId="s" trashPort={{ list, issueConfirmation, empty }} onSessionChanged={vi.fn()} />);
  await screen.findByRole("option");
  fireEvent.click(screen.getByRole("button", { name: "清空回收站" }));
  const dialog = within(await screen.findByRole("dialog"));
  expect(dialog.getByText(/全部 7 项/)).toBeVisible();
  fireEvent.click(dialog.getByRole("button", { name: "清空回收站" }));
  expect(await screen.findByText(/全部 8 项/)).toBeVisible();
  expect(empty).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "s", confirmationToken: "one" });
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "清空回收站" }));
  expect(await screen.findByText("回收站为空")).toBeVisible();
  expect(empty).toHaveBeenLastCalledWith({ expectedSessionId: "s", confirmationToken: "two" });
});

it("UI-62 the card 永久删除 names a single item and counts several", async () => {
  const item = (id: string, name: string) => ({ id, name, kind: "file" as const, category: "doc" as const, sizeBytes: null, purgeAt: null,
    originalParentId: null, originalPathLabel: "根目录", retentionLabel: null });
  const list = vi.fn<TrashPort["list"]>().mockResolvedValue({
    items: [item("a", "文档.pdf"), item("b", "清单.txt")], nextCursor: null, discoveredTotalCount: 2, scopeEpoch: 0,
  });
  const issueConfirmation = vi.fn<NonNullable<TrashPort["issueConfirmation"]>>(async ({ scope }) =>
    ({ confirmationToken: "one", scope: scope as { kind: "delete_selected"; targetIds: string[] } }));
  render(<TrashPage sessionId="s" trashPort={{ list, issueConfirmation, deletePermanently: vi.fn() }} onSessionChanged={vi.fn()} />);
  fireEvent.click(await screen.findByRole("option", { name: /清单\.txt/ }));
  const remove = () => within(document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!).getByRole("button", { name: "永久删除" });
  fireEvent.click(remove());
  expect(await screen.findByText("将永久删除「清单.txt」，此操作不可撤销。")).toBeVisible();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "取消" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(screen.getByRole("option", { name: /文档\.pdf/ }), { ctrlKey: true });
  fireEvent.click(remove());
  expect(await screen.findByText("将永久删除选中的 2 项，此操作不可撤销。")).toBeVisible();
});
