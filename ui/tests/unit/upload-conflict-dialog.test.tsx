import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { UploadConflictDialog } from "../../src/features/uploads";

function renderDialog(count: number) {
  const onCancel = vi.fn();
  const onKeepBoth = vi.fn();
  const onSkip = vi.fn();
  render(
    <UploadConflictDialog
      open
      name="同名.pdf"
      count={count}
      onCancel={onCancel}
      onKeepBoth={onKeepBoth}
      onSkip={onSkip}
    />,
  );
  return { onCancel, onKeepBoth, onSkip };
}

it("shows the official single-file question with the three actions", () => {
  const { onCancel, onKeepBoth, onSkip } = renderDialog(1);
  expect(screen.getByText("发现已上传的同名文件 同名.pdf，您希望如何处理？")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "取消上传" }));
  fireEvent.click(screen.getByRole("button", { name: "保留两者" }));
  fireEvent.click(screen.getByRole("button", { name: "跳过这些文件" }));
  expect(onCancel).toHaveBeenCalledOnce();
  expect(onKeepBoth).toHaveBeenCalledOnce();
  expect(onSkip).toHaveBeenCalledOnce();
});

it("uses the 等 N 项 form for multiple collisions", () => {
  renderDialog(3);
  expect(screen.getByText("发现已上传的同名文件 同名.pdf 等 3 项，您希望如何处理？")).toBeVisible();
  expect(screen.getByRole("button", { name: "取消上传" })).toBeVisible();
  expect(screen.getByRole("button", { name: "保留两者" })).toBeVisible();
  expect(screen.getByRole("button", { name: "跳过这些文件" })).toBeVisible();
});
