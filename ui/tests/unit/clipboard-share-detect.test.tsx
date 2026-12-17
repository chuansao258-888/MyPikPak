import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ClipboardShareDialog } from "../../src/features/clipboard";
import {
  CLIPBOARD_SHARE_INTERVAL_MS,
  useClipboardShareDetect,
} from "../../src/features/clipboard/hooks/useClipboardShareDetect";
import {
  shareCodeFromMatchedUrl,
  shareHitKey,
  shareHitLabel,
  type ClipboardShareHit,
} from "../../src/domain/clipboard";

const HIT: ClipboardShareHit = { url: "https://mypikpak.com/s/CLIP1UNIT0000000000A", passcode: "k7f2" };
const OTHER: ClipboardShareHit = { url: "https://mypikpak.com/s/CLIP1UNIT0000000000B", passcode: null };

function focus() {
  act(() => {
    window.dispatchEvent(new Event("focus"));
  });
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

describe("CLIP-1 clipboard share detection", () => {
  it("CLIP-1 preference off performs zero clipboard reads", async () => {
    const readShare = vi.fn(async () => HIT);
    const onFound = vi.fn();
    renderHook(() => useClipboardShareDetect({
      enabled: false,
      sessionId: "s1",
      readShare,
      onFound,
    }));
    focus();
    await flush();
    expect(readShare).not.toHaveBeenCalled();
    expect(onFound).not.toHaveBeenCalled();
  });

  it("CLIP-1 focus throttle suppresses repeat reads", async () => {
    let clock = 10_000;
    const readShare = vi.fn(async () => null);
    renderHook(() => useClipboardShareDetect({
      enabled: true,
      sessionId: "s1",
      readShare,
      onFound: () => undefined,
      now: () => clock,
    }));
    focus();
    await flush();
    expect(readShare).toHaveBeenCalledTimes(1);
    // Refocus inside the 2 s window (alt-tab flicker): no second read.
    clock += CLIPBOARD_SHARE_INTERVAL_MS - 1;
    focus();
    await flush();
    expect(readShare).toHaveBeenCalledTimes(1);
    clock += 1;
    focus();
    await flush();
    expect(readShare).toHaveBeenCalledTimes(2);
  });

  it("CLIP-1 toast dedupe after ignore", async () => {
    let clock = 10_000;
    let next: ClipboardShareHit | null = HIT;
    const onFound = vi.fn();
    renderHook(() => useClipboardShareDetect({
      enabled: true,
      sessionId: "s1",
      readShare: async () => next,
      onFound,
      now: () => clock,
    }));
    focus();
    await flush();
    expect(onFound).toHaveBeenCalledTimes(1);
    // User ignores the bar; the same content must not re-prompt.
    clock += 10 * CLIPBOARD_SHARE_INTERVAL_MS;
    focus();
    await flush();
    expect(onFound).toHaveBeenCalledTimes(1);
    // Different content prompts once again.
    next = OTHER;
    clock += 10 * CLIPBOARD_SHARE_INTERVAL_MS;
    focus();
    await flush();
    expect(onFound).toHaveBeenCalledTimes(2);
    expect(onFound).toHaveBeenNthCalledWith(2, OTHER);
  });

  it("CLIP-1 session change resets prompt memory and reads stay fenced", async () => {
    const onFound = vi.fn();
    let clock = 10_000;
    const { rerender } = renderHook(({ sessionId }: { sessionId: string }) =>
      useClipboardShareDetect({
        enabled: true, sessionId, readShare: async () => HIT, onFound, now: () => clock,
      }), { initialProps: { sessionId: "s1" } });
    focus();
    await flush();
    expect(onFound).toHaveBeenCalledTimes(1);
    clock += 10 * CLIPBOARD_SHARE_INTERVAL_MS;
    rerender({ sessionId: "s2" });
    focus();
    await flush();
    expect(onFound).toHaveBeenCalledTimes(2);
  });
});

describe("CLIP-1 pure helpers", () => {
  it("shareCodeFromMatchedUrl reads the whitelisted /s/ segment", () => {
    expect(shareCodeFromMatchedUrl("https://mypikpak.com/s/AbC-123_x")).toBe("AbC-123_x");
    expect(shareCodeFromMatchedUrl("https://www.mypikpak.com/s/X1?parent_name=y")).toBe("X1");
    expect(shareCodeFromMatchedUrl("https://mypikpak.com/s/")).toBeNull();
  });

  it("shareHitKey separates distinct content; shareHitLabel masks the passcode", () => {
    expect(shareHitKey(HIT)).not.toBe(shareHitKey(OTHER));
    expect(shareHitKey(HIT)).toBe(shareHitKey({ ...HIT }));
    const label = shareHitLabel(HIT, "已含提取码");
    expect(label).not.toContain("k7f2");
    expect(label).toContain("已含提取码");
    expect(shareHitLabel(OTHER, "已含提取码")).not.toContain("已含提取码");
  });
});

describe("CLIP-3d clipboard share modal dialog", () => {
  it("CLIP-3a opens a modal dialog with a 16:10 card and 转存 / 忽略", () => {
    const onTransfer = vi.fn();
    const onClose = vi.fn();
    render(
      <ClipboardShareDialog hit={OTHER} sessionId="s1" onTransfer={onTransfer} onClose={onClose} />,
    );
    const dialog = screen.getByRole("dialog", { name: "发现分享链接" });
    expect(dialog).toHaveClass("mp-clipboard-share-dialog");
    expect(dialog.querySelector(".mp-clipboard-preview")).not.toBeNull();
    expect(dialog.textContent).not.toContain("magnet:");
    fireEvent.click(screen.getByRole("button", { name: "转存" }));
    expect(onTransfer).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "忽略" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("CLIP-3d previews read-only metadata and fills the card", async () => {
    const resolve = vi.fn().mockResolvedValue({
      status: "ok",
      snapshot: { titleLabel: "海边日记合集", items: [{ id: "1" }, { id: "2" }, { id: "3" }] },
    });
    render(
      <ClipboardShareDialog hit={OTHER} sessionId="s1" resolve={{ resolve }}
        onTransfer={vi.fn()} onClose={vi.fn()} />,
    );
    const dialog = await screen.findByRole("dialog", { name: "发现分享链接" });
    await waitFor(() => expect(dialog).toHaveTextContent("海边日记合集"));
    expect(dialog).toHaveTextContent("3 个文件");
    expect(resolve).toHaveBeenCalledWith({
      shareCode: "CLIP1UNIT0000000000B", expectedSessionId: "s1",
    });
  });

  it("CLIP-3d a passcode hit is never previewed and never printed", async () => {
    const resolve = vi.fn();
    render(
      <ClipboardShareDialog hit={HIT} sessionId="s1" resolve={{ resolve }}
        onTransfer={vi.fn()} onClose={vi.fn()} />,
    );
    const dialog = await screen.findByRole("dialog", { name: "发现分享链接" });
    // The passcode badge is announced, the value itself stays masked (CLIP-1d).
    expect(dialog).toHaveTextContent("已含提取码");
    expect(dialog.textContent).not.toContain("k7f2");
    expect(resolve).not.toHaveBeenCalled();
  });

  it("CLIP-3d falls back to the detected label when the share needs a passcode", async () => {
    const resolve = vi.fn().mockResolvedValue({ status: "passcode_required" });
    render(
      <ClipboardShareDialog hit={OTHER} sessionId="s1" resolve={{ resolve }}
        onTransfer={vi.fn()} onClose={vi.fn()} />,
    );
    const dialog = await screen.findByRole("dialog", { name: "发现分享链接" });
    await waitFor(() => expect(dialog).toHaveTextContent("需要提取码"));
    // The card keeps the detected (truncated, masked) URL as its label.
    expect(dialog).toHaveTextContent("mypikpak.com/s/CLIP1UNIT00000");
  });

  it("CLIP-3d a failed preview degrades to the URL without blocking the dialog", async () => {
    const resolve = vi.fn().mockRejectedValue(new Error("network"));
    render(
      <ClipboardShareDialog hit={OTHER} sessionId="s1" resolve={{ resolve }}
        onTransfer={vi.fn()} onClose={vi.fn()} />,
    );
    const dialog = await screen.findByRole("dialog", { name: "发现分享链接" });
    await waitFor(() =>
      expect(dialog.querySelector(".mp-clipboard-preview-meta")).toHaveTextContent("mypikpak.com"));
    expect(screen.getByRole("button", { name: "转存" })).toBeEnabled();
  });
});
