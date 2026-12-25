// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Dialog } from "../../src/components";

afterEach(cleanup);

function dialogView(open: boolean, actionDisabled: boolean, showAction: boolean, onClose = vi.fn()) {
  return render(
    <Dialog open={open} title="对话框" closeLabel="关闭" originElement={null} onClose={onClose}>
      <div className="mp-dialog-body">
        {showAction ? <button type="button" disabled={actionDisabled}>操作</button> : null}
      </div>
      <footer className="mp-dialog-footer"><button type="button">取消</button></footer>
    </Dialog>,
  );
}

describe("LC-37 shared dialog keeps Esc and Tab working when the focused control leaves", () => {
  it("moves focus to the panel when the focused button is removed", async () => {
    const onClose = vi.fn();
    const view = dialogView(true, false, true, onClose);
    const action = screen.getByRole("button", { name: "操作" });
    action.focus();
    expect(action).toHaveFocus();
    view.rerender(
      <Dialog open title="对话框" closeLabel="关闭" originElement={null} onClose={onClose}>
        <div className="mp-dialog-body" />
        <footer className="mp-dialog-footer"><button type="button">取消</button></footer>
      </Dialog>,
    );
    const panel = screen.getByRole("dialog");
    await waitFor(() => expect(panel).toHaveFocus());
    fireEvent.keyDown(panel, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("moves focus to the panel when the focused button is disabled", async () => {
    const onClose = vi.fn();
    const view = dialogView(true, false, true, onClose);
    const action = screen.getByRole("button", { name: "操作" });
    action.focus();
    view.rerender(
      <Dialog open title="对话框" closeLabel="关闭" originElement={null} onClose={onClose}>
        <div className="mp-dialog-body"><button type="button" disabled>操作</button></div>
        <footer className="mp-dialog-footer"><button type="button">取消</button></footer>
      </Dialog>,
    );
    const panel = screen.getByRole("dialog");
    await waitFor(() => expect(panel).toHaveFocus());
    fireEvent.keyDown(panel, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
