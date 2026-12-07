import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { DownloadConfirmDialog } from "../../src/features/transfers";
import type { DriveEntry } from "../../src/domain/drive";
import { port } from "./transfer-fixture";

const originalAnimate = HTMLElement.prototype.animate;

afterEach(() => {
  HTMLElement.prototype.animate = originalAnimate;
  cleanup();
});

const entry: DriveEntry = {
  id: "entry-1", name: "fixture.bin", kind: "file", category: "other", sizeBytes: 100, modifiedAt: null, starred: false,
};

function dialogNode() {
  const dialog = document.querySelector<HTMLDialogElement>("dialog.mp-download-dialog")!;
  const close = vi.fn(() => dialog.removeAttribute("open"));
  const showModal = vi.fn(() => dialog.setAttribute("open", ""));
  Object.assign(dialog, { close, showModal, show: vi.fn(() => dialog.setAttribute("open", "")) });
  return { dialog, showModal };
}

it("fx_dlg_2_download_confirm_reopen interrupts the exit for a new request with unchanged entries", async () => {
  let resolveExit!: (value: Animation) => void;
  const finished = new Promise<Animation>((resolve) => { resolveExit = resolve; });
  const cancel = vi.fn();
  const commitStyles = vi.fn();
  HTMLElement.prototype.animate = vi.fn(() => ({ cancel, commitStyles, finished } as unknown as Animation));

  const entries = [entry];
  const transferPort = port();
  const onClose = vi.fn();
  const props = {
    entries, sessionId: "session-1", transferPort, onClose, onEnqueued: vi.fn(), onSessionChanged: vi.fn(),
  };
  const { rerender } = render(<DownloadConfirmDialog {...props} openRequest={{ request: 1 }} />);
  await screen.findByText("下载", { exact: true });

  const { dialog, showModal } = dialogNode();
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(onClose).not.toHaveBeenCalled();
  expect(dialog.inert).toBe(true);

  // A second request for the same selection arrives while the exit is still running.
  rerender(<DownloadConfirmDialog {...props} openRequest={{ request: 2 }} />);

  expect(dialog.inert).toBe(false);
  expect(dialog.style.pointerEvents).toBe("");
  expect(showModal).toHaveBeenCalled();
  expect(document.activeElement).toBe(dialog.querySelector(".mp-detail-close"));
  expect(dialog).toHaveAttribute("open");

  await act(async () => { resolveExit({} as Animation); });

  expect(onClose).not.toHaveBeenCalled();
  expect(dialog).toHaveAttribute("open");
});
