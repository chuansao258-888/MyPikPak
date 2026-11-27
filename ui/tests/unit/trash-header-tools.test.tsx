import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashHeaderTools } from "../../src/components/TrashHeaderTools";

it("preserves empty disabled state, refresh callback, and hidden separator", () => {
  const onRefresh = vi.fn();
  render(<TrashHeaderTools countText="共 1 项" refreshLabel="刷新" emptyLabel="清空回收站" emptyDisabled onRefresh={onRefresh} onEmpty={vi.fn()} />);
  expect(screen.getByRole("button", { name: "清空回收站" })).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "刷新" }));
  expect(onRefresh).toHaveBeenCalledOnce();
  expect(document.querySelector(".mp-trash-tools-separator")).toHaveAttribute("aria-hidden", "true");
});
