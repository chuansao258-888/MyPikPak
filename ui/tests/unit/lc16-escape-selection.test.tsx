import { fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { expect, it, vi } from "vitest";
import { useBlankClickClear } from "../../src/components/useBlankClickClear";

function Listing({ clear, hidden }: { clear: () => void; hidden?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const onKeyDown = useBlankClickClear(ref, clear);
  return <div hidden={hidden} aria-hidden={hidden}>
    <div ref={ref} onKeyDown={onKeyDown} data-testid={hidden ? "hidden-list" : "visible-list"}>
      <button>Row</button>
    </div>
  </div>;
}

function setup() {
  const clear = vi.fn();
  const hiddenClear = vi.fn();
  render(<div className="mp-shell">
    <button>Sidebar</button>
    <input aria-label="Search" />
    <Listing clear={clear} />
    <Listing clear={hiddenClear} hidden />
  </div>);
  const visible = screen.getByTestId("visible-list");
  vi.spyOn(visible, "getClientRects").mockReturnValue([new DOMRect(0, 0, 20, 20)] as unknown as DOMRectList);
  return { clear, hiddenClear };
}

it("LC-16 Escape from sidebar focus clears only the visible selection", () => {
  const { clear, hiddenClear } = setup();
  const sidebar = screen.getByRole("button", { name: "Sidebar" });
  sidebar.focus();
  fireEvent.keyDown(sidebar, { key: "Escape" });
  expect(clear).toHaveBeenCalledOnce();
  expect(hiddenClear).not.toHaveBeenCalled();
});

it("LC-16 Escape belongs to the text field, menu or dialog first", () => {
  const { clear } = setup();
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Search" }), { key: "Escape" });
  for (const role of ["menu", "dialog"]) {
    const overlay = render(<div role={role} />);
    fireEvent.keyDown(screen.getByRole("button", { name: "Sidebar" }), { key: "Escape" });
    overlay.unmount();
  }
  expect(clear).not.toHaveBeenCalled();
});

