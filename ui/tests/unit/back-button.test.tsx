// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { BackButton } from "../../src/components/BackButton";

describe("BackButton (LIB-B28)", () => {
  it("renders the shared round chevron control with its label", () => {
    const onClick = vi.fn();
    const view = render(<BackButton label="返回作品列表" onClick={onClick} />);
    const button = screen.getByRole("button", { name: "返回作品列表" });
    expect(button.className).toContain("mp-cinema-back");
    expect(button.textContent).toBe("");
    expect(view.container.querySelector("svg")).toBeTruthy();
    fireEvent.click(button);
    expect(onClick).toHaveBeenCalledOnce();
  });
});
