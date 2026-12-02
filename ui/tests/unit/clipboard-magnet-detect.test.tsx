import { fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  CLIPBOARD_MAGNET_INTERVAL_MS,
  ClipboardMagnetBar,
  useClipboardMagnetDetect,
} from "../../src/features/clipboard";
import type { ClipboardMagnetHit, ClipboardShareHit } from "../../src/domain/clipboard";
import { clipboardBars, flushPromises, focusWindow, mountClipboardApp } from "./clipboard-app-harness";

const HIT: ClipboardMagnetHit = {
  grantId: "grant-magnet-1",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "演示磁力链接",
};
const OTHER: ClipboardMagnetHit = {
  grantId: "grant-magnet-2",
  fingerprint: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
  displayName: "另一个磁力链接",
};
const SHARE_HIT: ClipboardShareHit = {
  url: "https://mypikpak.com/s/CLIP2DEMO000000000A",
  passcode: null,
};

describe("CLIP-2c clipboard magnet detection", () => {
  it("CLIP-2c preference off performs zero detection calls", async () => {
    const detectMagnet = vi.fn(async () => HIT);
    const onFound = vi.fn();
    renderHook(() => useClipboardMagnetDetect({
      enabled: false,
      sessionId: "s1",
      detectMagnet,
      onFound,
    }));
    focusWindow();
    await flushPromises();
    expect(detectMagnet).not.toHaveBeenCalled();
    expect(onFound).not.toHaveBeenCalled();
  });

  it("CLIP-2c focus triggers detection with the 2 s throttle", async () => {
    let clock = 10_000;
    const detectMagnet = vi.fn(async () => HIT);
    const onFound = vi.fn();
    renderHook(() => useClipboardMagnetDetect({
      enabled: true,
      sessionId: "s1",
      detectMagnet,
      onFound,
      now: () => clock,
    }));
    focusWindow();
    await flushPromises();
    expect(detectMagnet).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "s1" });
    expect(onFound).toHaveBeenCalledExactlyOnceWith(HIT);

    // Refocus inside the 2 s window (alt-tab flicker): no second call.
    clock += CLIPBOARD_MAGNET_INTERVAL_MS - 1;
    focusWindow();
    await flushPromises();
    expect(detectMagnet).toHaveBeenCalledTimes(1);
    clock += 1;
    focusWindow();
    await flushPromises();
    expect(detectMagnet).toHaveBeenCalledTimes(2);
  });

  it("CLIP-2c dedupes by fingerprint until the session changes", async () => {
    let clock = 10_000;
    let next: ClipboardMagnetHit | null = HIT;
    const onFound = vi.fn();
    const { rerender } = renderHook(({ sessionId }: { sessionId: string }) =>
      useClipboardMagnetDetect({
        enabled: true,
        sessionId,
        detectMagnet: async () => next,
        onFound,
        now: () => clock,
      }), { initialProps: { sessionId: "s1" } });
    focusWindow();
    await flushPromises();
    expect(onFound).toHaveBeenCalledTimes(1);

    // The same link after the throttle window is never re-prompted.
    clock += 10 * CLIPBOARD_MAGNET_INTERVAL_MS;
    focusWindow();
    await flushPromises();
    expect(onFound).toHaveBeenCalledTimes(1);

    // A different link prompts again.
    next = OTHER;
    clock += 10 * CLIPBOARD_MAGNET_INTERVAL_MS;
    focusWindow();
    await flushPromises();
    expect(onFound).toHaveBeenNthCalledWith(2, OTHER);

    // Switching accounts resets the prompt memory.
    next = HIT;
    rerender({ sessionId: "s2" });
    clock += 10 * CLIPBOARD_MAGNET_INTERVAL_MS;
    focusWindow();
    await flushPromises();
    expect(onFound).toHaveBeenCalledTimes(3);
  });

  it("CLIP-2c bar shows the display name and offers 添加 / 忽略", () => {
    const onAdd = vi.fn();
    const onDismiss = vi.fn();
    render(<ClipboardMagnetBar hit={HIT} onAdd={onAdd} onDismiss={onDismiss} />);
    const bar = screen.getByRole("status");
    expect(bar).toHaveClass("mp-clipboard-magnet");
    expect(bar).toHaveTextContent("检测到磁力链接");
    expect(bar).toHaveTextContent("演示磁力链接");
    // Only the grant id travels: no raw magnet text in the UI (CLIP-2b).
    expect(bar.textContent).not.toContain("magnet:");
    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    expect(onAdd).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "忽略" }));
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("CLIP-2c 添加 opens CloudCreateDialog with the magnet grant prefilled", async () => {
    const app = mountClipboardApp({ magnet: HIT });
    focusWindow();
    await flushPromises();
    fireEvent.click(await screen.findByRole("button", { name: "添加" }));
    const dialog = await screen.findByRole("dialog", { name: "粘贴链接或打开种子" });
    expect(dialog).toHaveTextContent("演示磁力链接");
    // The grant is prefilled for confirmation, never auto-submitted.
    expect(app.cloudPort.createTasks).not.toHaveBeenCalled();
    expect(app.cloudPort.readClipboardMagnet).not.toHaveBeenCalled();
  });

  it("CLIP-2d magnet takes priority and reveals the pending share bar after dismissal", async () => {
    const app = mountClipboardApp({ magnet: HIT, share: SHARE_HIT });
    focusWindow();
    await flushPromises();
    await waitFor(() => expect(clipboardBars()).toHaveLength(1));
    expect(clipboardBars()[0]).toHaveClass("mp-clipboard-magnet");
    expect(screen.queryByRole("button", { name: "转存" })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "忽略" }));
    await waitFor(() => expect(clipboardBars()).toHaveLength(1));
    expect(clipboardBars()[0]).not.toHaveClass("mp-clipboard-magnet");
    expect(clipboardBars()[0]).toHaveTextContent("检测到分享链接");
    expect(app.clipboardPort.detectMagnet).toHaveBeenCalledTimes(1);
    expect(app.clipboardPort.readShare).toHaveBeenCalledTimes(1);
  });
});
