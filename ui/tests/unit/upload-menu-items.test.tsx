import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { UploadMenu } from "../../src/features/uploads";

it("renders single-line standard menu items and moves the hints into sr-only describedby text", async () => {
  const onPick = vi.fn();
  render(<UploadMenu onPick={onPick} />);
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: /^上传$/ }));

  const menu = screen.getByRole("menu", { name: "本地上传" });
  const item = within(menu).getByRole("menuitem", { name: "上传文件" });
  // Single-line item: visible label only, no two-line <small> hint inside the button.
  expect(item.querySelector("small")).toBeNull();
  expect(item.textContent).toBe("上传文件");

  // The hint stays reachable through aria-describedby as visually-hidden text inside the fixed menu.
  expect(item).toHaveAttribute("aria-describedby", "upload-hint-files");
  const hint = document.getElementById("upload-hint-files")!;
  expect(hint.textContent).toBe("选择本地文件上传");
  expect(hint.classList.contains("mp-sr-only")).toBe(true);
  expect(menu.contains(hint)).toBe(true);

  // Heading reuses the sort-popover heading style class.
  const heading = menu.querySelector(".mp-sort-heading");
  expect(heading?.textContent).toBe("本地上传");

  await user.click(item);
  expect(onPick).toHaveBeenCalledWith("files");
  expect(screen.queryByRole("menu")).toBeNull();
});

it("keeps keyboard navigation across both modes", async () => {
  const onPick = vi.fn();
  render(<UploadMenu onPick={onPick} />);
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: /^上传$/ }));
  const menu = screen.getByRole("menu", { name: "本地上传" });
  expect(within(menu).getByRole("menuitem", { name: "上传文件" })).toHaveFocus();
  await user.keyboard("{ArrowDown}");
  expect(within(menu).getByRole("menuitem", { name: "上传文件夹" })).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(onPick).toHaveBeenCalledWith("folder");
});
