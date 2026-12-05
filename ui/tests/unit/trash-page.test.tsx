import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage, type TrashPort } from "../../src/features/trash";

it("uses the shared icon-only selection bar and keeps trash row actions accessible", async () => {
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
  const rowElement = await screen.findByRole("option");
  const row = within(rowElement);
  expect(row.queryByText("可在回收站管理")).toBeNull();
  const more = row.getByRole("button", { name: "更多操作 文档.pdf" });
  expect(more).toBeVisible();
  fireEvent.click(more);
  expect(screen.getByRole("menuitem", { name: "删除" })).toBeVisible();
  fireEvent.keyDown(screen.getByRole("menu", { name: "回收站条目操作" }), { key: "Escape" });
  fireEvent.click(rowElement);
  const selectionBar = document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!;
  expect(selectionBar).toBeTruthy();
  expect(within(selectionBar).getByRole("button", { name: "恢复" })).toHaveTextContent("");
  expect(within(selectionBar).getByRole("button", { name: "永久删除" })).toHaveTextContent("");
  fireEvent.click(row.getByRole("button", { name: /恢复/ }));
  expect(await screen.findByRole("button", { name: "重新选择位置" })).toBeVisible();
});
