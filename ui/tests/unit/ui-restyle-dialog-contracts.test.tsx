import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Dialog } from "../../src/components";
import { UploadConfirmDialog } from "../../src/features/uploads/dialogs/UploadConfirmDialog";
import { mockPanelAndElements, originTrigger, rect } from "./ui-restyle-test-helpers";

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  delete (HTMLElement.prototype as unknown as Record<string, unknown>).animate;
});

it("Dialog origin priority: explicit element > explicit null centre > undefined activeElement", () => {
  mockPanelAndElements(() => ({}));
  const first = originTrigger("trigger-a", rect(250, 200, 100, 40));
  const second = originTrigger("trigger-b", rect(600, 400, 40, 40));
  first.focus();

  const explicit = render(
    <Dialog open labelledBy="op-title" originElement={second} onClose={() => undefined}>
      <h2 id="op-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  explicit.rerender(
    <Dialog open={false} labelledBy="op-title" originElement={second} onClose={() => undefined}>
      <h2 id="op-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(second).toHaveFocus();
  explicit.unmount();

  first.focus();
  const centred = render(
    <Dialog open labelledBy="cn-title" originElement={null} onClose={() => undefined}>
      <h2 id="cn-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  centred.rerender(
    <Dialog open={false} labelledBy="cn-title" originElement={null} onClose={() => undefined}>
      <h2 id="cn-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(first).not.toHaveFocus();
  centred.unmount();

  first.focus();
  const inferred = render(
    <Dialog open labelledBy="in-title" onClose={() => undefined}>
      <h2 id="in-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  inferred.rerender(
    <Dialog open={false} labelledBy="in-title" onClose={() => undefined}>
      <h2 id="in-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(first).toHaveFocus();
  inferred.unmount();
  first.remove();
  second.remove();
});

it("Dialog applies explicit, inferred, and null origins to transformOrigin", () => {
  mockPanelAndElements(() => ({ panel: rect(200, 100, 400, 300) }));
  const inferred = originTrigger("origin-inferred-transform", rect(250, 200, 100, 40));
  const explicit = originTrigger("origin-explicit-transform", rect(650, 400, 40, 40));

  inferred.focus();
  const explicitView = render(<Dialog open labelledBy="explicit-transform" originElement={explicit} onClose={() => undefined}>
    <h2 id="explicit-transform">标题</h2><button type="button">OK</button>
  </Dialog>);
  // UI-R47: an in-viewport trigger outside the panel keeps its real centre so the
  // dialog grows from that trigger instead of clamping the origin to its edge.
  expect(screen.getByRole("dialog")).toHaveStyle({ transformOrigin: "470px 320px" });
  explicitView.unmount();

  inferred.focus();
  const inferredView = render(<Dialog open labelledBy="inferred-transform" onClose={() => undefined}>
    <h2 id="inferred-transform">标题</h2><button type="button">OK</button>
  </Dialog>);
  expect(screen.getByRole("dialog")).toHaveStyle({ transformOrigin: "100px 120px" });
  inferredView.unmount();

  inferred.focus();
  const nullView = render(<Dialog open labelledBy="null-transform" originElement={null} onClose={() => undefined}>
    <h2 id="null-transform">标题</h2><button type="button">OK</button>
  </Dialog>);
  expect(screen.getByRole("dialog")).toHaveStyle({ transformOrigin: "50% 50%" });
  nullView.unmount();
  inferred.remove();
  explicit.remove();
});

it("Dialog fallback skips disabled owners instead of leaving focus on body", () => {
  mockPanelAndElements(() => ({}));
  const disabled = document.createElement("button");
  disabled.dataset.dialogFocusFallback = "";
  disabled.disabled = true;
  document.body.append(disabled);
  const main = document.createElement("main");
  document.body.append(main);
  const origin = originTrigger("disabled-fallback-origin", rect(2000, 200, 40, 40));
  const view = render(<Dialog open labelledBy="disabled-fallback" originElement={origin} onClose={() => undefined}>
    <h2 id="disabled-fallback">标题</h2><button type="button">OK</button>
  </Dialog>);
  view.rerender(<Dialog open={false} labelledBy="disabled-fallback" originElement={origin} onClose={() => undefined}>
    <h2 id="disabled-fallback">标题</h2><button type="button">OK</button>
  </Dialog>);
  expect(main).toHaveFocus();
  expect(document.activeElement).not.toBe(document.body);
  view.unmount();
  origin.remove();
  disabled.remove();
  main.remove();
});

it("Upload target picker receives its visible change trigger as the dialog origin", () => {
  const chooseTarget = vi.fn();
  render(<UploadConfirmDialog
    candidates={[{ sourceGrantId: "source", displayName: "photo.jpg", relativeDir: "", kind: "file", fileCount: 1, emptyDirectoryCount: 0, totalBytes: 1 }]}
    target={{ id: null, name: "根目录" }} chooseTarget={chooseTarget} onPick={vi.fn()} onRemove={vi.fn()}
    onClose={vi.fn()} onConfirm={vi.fn()} busy={false} hidden={false} error={null} admission={null} />);
  const change = screen.getByRole("button", { name: "更改" });
  fireEvent.click(change);
  expect(chooseTarget).toHaveBeenCalledExactlyOnceWith(change);
});

it("UI-59 the upload card says that the app asks about a file of the same name", () => {
  render(<UploadConfirmDialog
    candidates={[{ sourceGrantId: "source", displayName: "photo.jpg", relativeDir: "", kind: "file", fileCount: 1, emptyDirectoryCount: 0, totalBytes: 1 }]}
    target={{ id: null, name: "根目录" }} onPick={vi.fn()} onRemove={vi.fn()}
    onClose={vi.fn()} onConfirm={vi.fn()} busy={false} hidden={false} error={null} admission={null} />);
  expect(screen.getByText("遇到同名文件会先询问，已有文件不会被覆盖。")).toBeVisible();
});

it("Dialog restores fallback for disconnected, hidden, zero-size and offscreen origins", () => {
  mockPanelAndElements(() => ({}));
  const main = document.createElement("main");
  document.body.append(main);
  const assertFallback = (label: string, box: DOMRect, attach = true) => {
    const trigger = document.createElement("button");
    trigger.id = `origin-${label}`;
    trigger.getBoundingClientRect = () => box;
    if (attach) document.body.append(trigger);
    const view = render(
      <Dialog open labelledBy={`fb-${label}`} originElement={trigger} onClose={() => undefined}>
        <h2 id={`fb-${label}`}>标题</h2><button type="button">OK</button>
      </Dialog>,
    );
    view.rerender(
      <Dialog open={false} labelledBy={`fb-${label}`} originElement={trigger} onClose={() => undefined}>
        <h2 id={`fb-${label}`}>标题</h2><button type="button">OK</button>
      </Dialog>,
    );
    expect(main, label).toHaveFocus();
    view.unmount();
    trigger.remove();
  };

  assertFallback("disconnected", rect(250, 200, 100, 40), false);
  const hidden = originTrigger("origin-hidden", rect(250, 200, 100, 40));
  hidden.style.visibility = "hidden";
  const hv = render(
    <Dialog open labelledBy="f-h" originElement={hidden} onClose={() => undefined}>
      <h2 id="f-h">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  hv.rerender(
    <Dialog open={false} labelledBy="f-h" originElement={hidden} onClose={() => undefined}>
      <h2 id="f-h">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(main).toHaveFocus();
  hv.unmount();
  hidden.remove();

  assertFallback("zero", rect(250, 200, 0, 0));
  assertFallback("left", rect(-200, 200, 100, 40));
  assertFallback("right", rect(1100, 200, 100, 40));
  assertFallback("top", rect(250, -100, 100, 40));
  assertFallback("bottom", rect(250, 800, 100, 40));
  main.remove();
});

it("Dialog restores focus to a partially offscreen origin (valid)", () => {
  mockPanelAndElements(() => ({}));
  const trigger = originTrigger("origin-partial", rect(-50, 200, 100, 40));
  const view = render(
    <Dialog open labelledBy="pt-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="pt-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  view.rerender(
    <Dialog open={false} labelledBy="pt-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="pt-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(trigger).toHaveFocus();
  view.unmount();
  trigger.remove();
});

it("Dialog restores focus to a valid origin and falls back to the caller owner otherwise", () => {
  mockPanelAndElements(() => ({}));
  const trigger = originTrigger("origin-focus", rect(250, 200, 100, 40));
  trigger.focus();
  const view = render(
    <Dialog open labelledBy="focus-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(screen.getByRole("button", { name: "确定" })).toHaveFocus();
  view.rerender(
    <Dialog open={false} labelledBy="focus-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(trigger).toHaveFocus();

  const main = document.createElement("main");
  document.body.append(main);
  const stray = document.createElement("button");
  stray.getBoundingClientRect = () => rect(10, 10, 10, 10);
  const second = render(
    <Dialog open labelledBy="focus-title" originElement={stray} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  second.rerender(
    <Dialog open={false} labelledBy="focus-title" originElement={stray} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(main).toHaveFocus();
  expect(document.activeElement).not.toBe(document.body);
  main.remove();
  trigger.remove();
});

it("Dialog keeps its exit/focus chain under reduced motion", () => {
  mockPanelAndElements(() => ({}));
  document.documentElement.dataset.reducedMotion = "true";
  const trigger = originTrigger("origin-rm", rect(250, 200, 100, 40));
  trigger.focus();
  const view = render(
    <Dialog open labelledBy="rm-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="rm-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(screen.getByRole("dialog")).toBeInTheDocument();
  view.rerender(
    <Dialog open={false} labelledBy="rm-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="rm-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(trigger).toHaveFocus();
  delete document.documentElement.dataset.reducedMotion;
  trigger.remove();
});


