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

it("fx_dlg_2_download_confirm_reopen keeps one shared dialog for a new request with unchanged entries", async () => {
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

  const dialog = screen.getByRole("dialog", { name: "下载到 PC" });
  expect(document.querySelector("dialog")).toBeNull();
  expect(screen.getAllByRole("dialog", { name: "下载到 PC" })).toHaveLength(1);
  // KBD-2: the dialog stands on 确认下载, never on ✕.
  expect(screen.getByRole("button", { name: "确认下载" })).toHaveFocus();

  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(onClose).not.toHaveBeenCalled();

  // A second request for the same selection arrives while the exit animation is still running.
  rerender(<DownloadConfirmDialog {...props} openRequest={{ request: 2 }} />);

  expect(screen.getAllByRole("dialog", { name: "下载到 PC" })).toHaveLength(1);
  expect(dialog.isConnected).toBe(true);
  expect(screen.getByRole("button", { name: "确认下载" })).toHaveFocus();
  expect(transferPort.prepareDestination).toHaveBeenCalledOnce();

  await act(async () => { resolveExit({} as Animation); });
  expect(onClose).toHaveBeenCalledOnce();
});
