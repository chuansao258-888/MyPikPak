import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage, type TrashPort } from "../../src/features/trash";

it("renders null retention and row actions without an overflow menu", async () => {
  const list: TrashPort["list"] = async () => ({
    items: [{ id: "a", name: "文档.pdf", kind: "file", category: "doc", sizeBytes: null, deletedAt: null,
      originalParentId: null, originalPathLabel: "根目录", retentionLabel: null }],
    nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
  });
  const restore = vi.fn<NonNullable<TrashPort["restore"]>>().mockResolvedValue({
    status: "original_parent_missing", missingEntryIds: ["a"], originalPathLabel: "原文件夹",
  });
  render(<TrashPage sessionId="s" trashPort={{ list, restore, issueConfirmation: vi.fn(), deletePermanently: vi.fn() }}
    listFolders={vi.fn()} onSessionChanged={vi.fn()} />);
  const row = within(await screen.findByRole("option"));
  expect(row.getByText("可在回收站管理")).toBeVisible();
  expect(row.queryByRole("button", { name: "更多操作" })).toBeNull();
  expect(row.getByRole("button", { name: "永久删除此项" })).toBeVisible();
  fireEvent.click(row.getByRole("button", { name: "恢复此文件" }));
  expect(await screen.findByRole("button", { name: "重新选择位置" })).toBeVisible();
});
