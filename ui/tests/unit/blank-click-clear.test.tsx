import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { FileList, type CollectionEntry } from "../../src/components";

const items: CollectionEntry[] = ["one", "two"].map((id) => ({ id, name: id, kind: "file", category: "other", sizeLabel: "1", modifiedLabel: "now", starred: false }));
const labels = { collectionAriaLabel: "files", colName: "name", colSize: "size", colModified: "date", folderKindLabel: "folder", starredLabel: "star" };

function Fixture({ mode = "grid" }: { mode?: "grid" | "list" }) {
  const [selected, setSelected] = useState(["one", "two"]);
  return <FileList items={items} selectedIds={selected} viewMode={mode} labels={labels}
    onClearSelection={() => setSelected([])} onSelect={(id) => setSelected([id])} onOpen={() => undefined} />;
}
function blankClick(target: Element, modifiers = {}) {
  fireEvent.pointerDown(target, { button: 0, ...modifiers });
  fireEvent.pointerUp(target, { button: 0, ...modifiers });
  fireEvent.click(target, { button: 0, ...modifiers });
}
function selected() { return screen.queryAllByRole("option", { selected: true }).length; }

describe("BRW-B16", () => {
  it.each(["grid", "list"] as const)("BRW-B16 blank click clears selection (%s)", (mode) => {
    render(<Fixture mode={mode} />); blankClick(screen.getByRole("listbox")); expect(selected()).toBe(0);
  });
  it("BRW-B16 modifier click on blank keeps selection", () => {
    render(<Fixture />); for (const key of ["ctrlKey", "metaKey", "shiftKey"]) blankClick(screen.getByRole("listbox"), { [key]: true }); expect(selected()).toBe(2);
  });
  it("BRW-B16 click on item parts never clears", () => {
    render(<Fixture />); blankClick(screen.getByText("one")); expect(selected()).toBe(1); expect(screen.getByRole("option", { name: /one/ })).toHaveAttribute("aria-selected", "true");
  });
  it("BRW-B16 drag from item to blank does not clear", () => {
    render(<Fixture />); fireEvent.pointerDown(screen.getByText("one"), { button: 0 }); fireEvent.pointerUp(screen.getByRole("listbox"), { button: 0 }); fireEvent.click(screen.getByRole("listbox")); expect(selected()).toBe(2);
  });
  it("BRW-B16 escape clears selection", () => {
    render(<Fixture />); fireEvent.keyDown(screen.getByRole("option", { name: /one/ }), { key: "Escape" }); expect(selected()).toBe(0);
  });
  it("BRW-B16 right-click blank keeps selection", () => {
    render(<Fixture />); fireEvent.pointerDown(screen.getByRole("listbox"), { button: 2 }); fireEvent.contextMenu(screen.getByRole("listbox"), { button: 2 }); expect(selected()).toBe(2);
  });
  it("clears selection when clicking blank workspace areas outside the list (header, toolbar, shell)", () => {
    const { container } = render(
      <div className="mp-shell">
        <div className="mp-toolbar" data-testid="toolbar-blank"><button type="button">新建文件夹</button></div>
        <div className="mp-content-title-row" data-testid="title-blank"><h1>全部文件</h1></div>
        <div className="mp-content-scroll" data-testid="scroll-blank">
          <div className="mp-page-slot"><Fixture /></div>
        </div>
        <div className="mp-selection-bar" data-open="true" data-testid="sel-bar"><button type="button">下载</button></div>
      </div>,
    );
    const list = container.querySelector(".mp-file-grid")!;
    Object.defineProperty(list, "getClientRects", { value: () => [{ width: 800, height: 400 }] });

    // Clicking toolbar button or selection bar must keep selection.
    blankClick(screen.getByRole("button", { name: "新建文件夹" }));
    expect(selected()).toBe(2);
    blankClick(screen.getByTestId("sel-bar"));
    expect(selected()).toBe(2);

    // Clicking blank space in title row clears selection.
    blankClick(screen.getByTestId("title-blank"));
    expect(selected()).toBe(0);
  });
});
