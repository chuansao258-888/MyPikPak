import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Dialog, Icon } from "../../src/components";
import { formatByteSize } from "../../src/domain/format";
import { DriveDetails } from "../../src/features/files/DriveDetails";
import { DriveMenu, DriveMenuSeparator } from "../../src/features/files/DriveMenu";
import { formatBytes } from "../../src/features/transfers/state/format";

afterEach(cleanup);

function dialog(onClose = vi.fn(), props: { pending?: boolean; dirty?: boolean } = {}) {
  render(<Dialog open labelledBy="round7-dialog" onClose={onClose} {...props}>
    <h2 id="round7-dialog">测试弹窗</h2><button type="button">操作</button>
  </Dialog>);
  const mask = document.querySelector<HTMLElement>(".mp-dialog-mask")!;
  return { onClose, mask, panel: mask.querySelector<HTMLElement>("[role=dialog]")! };
}

it("UI-R54 only light-dismisses after a primary pointer begins and ends on the mask", () => {
  const { onClose, mask } = dialog();
  fireEvent.pointerDown(mask, { button: 0 });
  fireEvent.pointerUp(mask, { button: 0 });
  expect(onClose).toHaveBeenCalledOnce();

  const second = dialog();
  fireEvent.pointerDown(second.panel, { button: 0 });
  fireEvent.pointerUp(second.mask, { button: 0 });
  fireEvent.pointerDown(second.mask, { button: 2 });
  fireEvent.pointerUp(second.mask, { button: 2 });
  expect(second.onClose).not.toHaveBeenCalled();
});

it("UI-R54 pending ignores the mask, while dirty nudges and Escape still closes", async () => {
  const pending = dialog(vi.fn(), { pending: true });
  fireEvent.pointerDown(pending.mask, { button: 0 });
  fireEvent.pointerUp(pending.mask, { button: 0 });
  expect(pending.onClose).not.toHaveBeenCalled();
  cleanup();

  const animate = vi.fn(() => ({ cancel: vi.fn(), finished: Promise.resolve() } as unknown as Animation));
  (HTMLElement.prototype as unknown as { animate: typeof animate }).animate = animate;
  const dirty = dialog(vi.fn(), { dirty: true });
  animate.mockClear();
  fireEvent.pointerDown(dirty.mask, { button: 0 });
  fireEvent.pointerUp(dirty.mask, { button: 0 });
  expect(dirty.onClose).not.toHaveBeenCalled();
  expect(animate).toHaveBeenCalledWith(
    [{ transform: "scale(1)" }, { transform: "scale(1.015)" }, { transform: "scale(1)" }],
    expect.objectContaining({ duration: 120 }),
  );
  fireEvent.keyDown(dirty.panel, { key: "Escape" });
  await Promise.resolve();
  expect(dirty.onClose).toHaveBeenCalledOnce();
});

it("UI-R54 DriveDetails closes only for an outside primary down/up pair on the mask", async () => {
  const close = vi.fn();
  render(<DriveDetails result={null} close={close} retry={vi.fn()} navigate={vi.fn()} />);
  const dialog = document.querySelector<HTMLElement>("[data-dialog=file-detail]")!;
  expect(dialog).toHaveAttribute("role", "dialog");
  expect(dialog).toHaveAccessibleName("详细信息");
  const mask = document.querySelector<HTMLElement>(".mp-dialog-mask")!;
  const panel = document.querySelector<HTMLElement>(".mp-detail-content")!;
  panel.getBoundingClientRect = () => new DOMRect(100, 100, 200, 200);
  fireEvent.pointerDown(panel, { button: 0, clientX: 150, clientY: 150 });
  fireEvent.pointerUp(mask, { button: 0, clientX: 150, clientY: 150 });
  expect(close).not.toHaveBeenCalled();
  fireEvent.pointerDown(mask, { button: 0, clientX: 20, clientY: 20 });
  fireEvent.pointerUp(mask, { button: 0, clientX: 20, clientY: 20 });
  await Promise.resolve();
  expect(close).toHaveBeenCalledOnce();
});

function oldFormat(bytes: number | null): string {
  if (bytes === null) return "—";
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

it("CA-4 keeps the byte formatter output identical at ladder boundaries", () => {
  for (const value of [0, 1023, 1024, 1.5 * 1024 ** 2, 1.8 * 1024 ** 3, null]) {
    expect(formatByteSize(value, "file", "—")).toBe(oldFormat(value));
    expect(formatBytes(value)).toBe(value === null ? "未知" : oldFormat(value));
  }
});

it("DriveMenu renders action separators and every supplied action can carry an icon", () => {
  const anchor = document.createElement("button");
  document.body.append(anchor);
  render(<DriveMenu className="mp-context-menu" label="条目操作" anchor={anchor} position={{ left: 0, top: 0 }} onClose={vi.fn()}>
    <button type="button" role="menuitem"><Icon name="download" size={16} />下载到 PC</button>
    <DriveMenuSeparator />
    <button type="button" role="menuitem" className="mp-menu-danger"><Icon name="trash" size={16} />移到回收站</button>
  </DriveMenu>);
  const menu = screen.getByRole("menu", { name: "条目操作" });
  expect(menu.querySelectorAll("[role=separator]")).toHaveLength(1);
  for (const item of ["下载到 PC", "移到回收站"]) {
    expect(screen.getByRole("menuitem", { name: item }).querySelector("svg")).not.toBeNull();
  }
});
