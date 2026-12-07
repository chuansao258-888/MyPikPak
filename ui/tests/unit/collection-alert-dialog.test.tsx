import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CollectionDeleteDialog } from "../../src/features/collections/components/CollectionDeleteDialog";
import { CollectionTrashDialog } from "../../src/features/collections/components/CollectionTrashDialog";

it("ui_r69_collection_delete_dialog_uses_alert_layout_and_desc", () => {
  const onCancel = vi.fn();
  const onConfirm = vi.fn();
  render(<CollectionDeleteDialog name="演员" preview={{ descendants: 1, distinctItems: 1 }} onCancel={onCancel} onConfirm={onConfirm} />);

  const dialog = screen.getByRole("dialog");
  expect(dialog.className).toContain("mp-dialog-panel--alert");
  const body = dialog.querySelector(".mp-dialog-body");
  expect(body).not.toBeNull();
  const desc = within(body as HTMLElement).getByText("包含 1 个子合集、1 个项目，云盘文件不受影响");
  expect(desc.className).toContain("mp-dialog-desc");

  const buttons = within(dialog).getAllByRole("button");
  expect(buttons).toHaveLength(2);
  expect(buttons[0]).toHaveTextContent("取消");
  expect(buttons[0]!.className).not.toContain("mp-btn--danger-tint");
  expect(buttons[1]).toHaveTextContent("删除合集");
  expect(buttons[1]!.className).toContain("mp-btn--danger-tint");

  fireEvent.click(buttons[0]!);
  expect(onCancel).toHaveBeenCalledTimes(1);
  fireEvent.click(buttons[1]!);
  expect(onConfirm).toHaveBeenCalledTimes(1);
});

it("ui_r69_collection_trash_dialog_uses_alert_layout_and_desc", () => {
  const onClose = vi.fn();
  const onConfirm = vi.fn();
  render(<CollectionTrashDialog open count={2} onClose={onClose} onConfirm={onConfirm} />);

  const dialog = screen.getByRole("dialog");
  expect(dialog.className).toContain("mp-dialog-panel--alert");
  const body = dialog.querySelector(".mp-dialog-body");
  expect(body).not.toBeNull();
  const desc = within(body as HTMLElement).getByText("将 2 个项目移入回收站，并从所有合集中移除。");
  expect(desc.className).toContain("mp-dialog-desc");

  const buttons = within(dialog).getAllByRole("button");
  expect(buttons).toHaveLength(2);
  expect(buttons[0]).toHaveTextContent("取消");
  expect(buttons[0]!.className).not.toContain("mp-btn--danger-tint");
  expect(buttons[1]).toHaveTextContent("移入回收站");
  expect(buttons[1]!.className).toContain("mp-btn--danger-tint");

  fireEvent.click(buttons[0]!);
  expect(onClose).toHaveBeenCalledTimes(1);
  fireEvent.click(buttons[1]!);
  expect(onConfirm).toHaveBeenCalledTimes(1);
});