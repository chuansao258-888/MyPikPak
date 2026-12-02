import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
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
    const label = shareHitLabel(HIT);
    expect(label).not.toContain("k7f2");
    expect(label).toContain("已含提取码");
    expect(shareHitLabel(OTHER)).not.toContain("已含提取码");
  });
});
