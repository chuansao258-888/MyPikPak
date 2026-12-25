import { fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  CLIPBOARD_MAGNET_INTERVAL_MS,
  ClipboardMagnetDialog,
  useClipboardMagnetDetect,
} from "../../src/features/clipboard";
import type { ClipboardMagnetHit, ClipboardShareHit } from "../../src/domain/clipboard";
import {
  clipboardBars,
  flushPromises,
  focusWindow,
  mountClipboardApp,
} from "./clipboard-app-harness";

const HIT: ClipboardMagnetHit = {
  kind: "magnet",
  grantId: "grant-magnet-1",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "演示磁力链接",
};
const OTHER: ClipboardMagnetHit = {
  kind: "magnet",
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

  it("CLIP-3c dialog shows the 16:10 preview card and the three actions", () => {
    const onOpenAdvanced = vi.fn();
    const onClose = vi.fn();
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks: vi.fn() }}
        target={{ id: null, name: "云盘根目录" }} onTargetChange={vi.fn()}
        onOpenAdvanced={onOpenAdvanced} onOpenTasks={vi.fn()} onClose={onClose} />,
    );
    const dialog = screen.getByRole("dialog", { name: "保存到 PikPak" });
    // CLIP-3a: a modal dialog, not the old bottom capsule.
    expect(dialog).toHaveClass("mp-clipboard-magnet-dialog");
    const card = dialog.querySelector(".mp-clipboard-preview");
    expect(card).toHaveAttribute("data-phase", "confirm");
    expect(card).toHaveTextContent("演示磁力链接");
    // Only the short fingerprint badge travels, never the raw magnet (CLIP-2b).
    expect(card).toHaveTextContent("a1b2c3d4");
    expect(dialog.textContent).not.toContain("magnet:");
    expect(screen.getByRole("button", { name: "云下载" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "高级添加" }));
    expect(onOpenAdvanced).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("CLIP-3c 立即添加 submits the grant and transitions in place to the result card", async () => {
    const createTasks = vi.fn().mockResolvedValue([{
      index: 0,
      operationId: "op-1",
      taskId: "cloud-task-9",
      errorCode: null,
      outcome: "confirmed",
      fileName: "海边纪录片.mkv",
      fileSize: 1073741824,
      thumbnailPreviewUrl: "http://mypikpak-thumb.localhost/abc",
    }]);
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks }}
        target={{ id: "folder-7", name: "影视" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onOpenTasks={vi.fn()} onClose={vi.fn()} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    const card = await waitFor(() => {
      const node = document.querySelector(".mp-clipboard-preview");
      expect(node).toHaveAttribute("data-phase", "result");
      return node;
    });
    // The official SpeedSave result card: thumbnail, name, size and status.
    expect(card).toHaveAttribute("data-thumbnail", "true");
    expect(card).toHaveTextContent("海边纪录片.mkv");
    expect(card).toHaveTextContent("已确认");
    expect(screen.getByRole("button", { name: "查看云下载" })).toBeVisible();
    expect(screen.getByRole("button", { name: "完成" })).toBeVisible();
    expect(createTasks).toHaveBeenCalledTimes(1);
    expect(createTasks.mock.calls[0]?.[0]).toMatchObject({
      expectedSessionId: "s1",
      targetFolderId: "folder-7",
      lines: [{ index: 0, kind: "magnet", grantId: "grant-magnet-1" }],
    });
    // Only the proxied handle reaches the DOM.
    expect(document.querySelector(".mp-clipboard-preview-image img")).toHaveAttribute(
      "src", "http://mypikpak-thumb.localhost/abc",
    );
  });

  it("LC-59 查看云下载 hands over the task that was just added", async () => {
    const createTasks = vi.fn().mockResolvedValue([{
      index: 0, operationId: "op-1", taskId: "cloud-task-9", errorCode: null, outcome: "confirmed",
    }]);
    const onOpenTasks = vi.fn();
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks }}
        target={{ id: null, name: "根目录" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onOpenTasks={onOpenTasks} onClose={vi.fn()} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    fireEvent.click(await screen.findByRole("button", { name: "查看云下载" }));
    expect(onOpenTasks).toHaveBeenCalledExactlyOnceWith(["cloud-task-9"]);
  });

  it("CLIP-3c a second click replays one submission, not two tasks", async () => {
    const createTasks = vi.fn().mockResolvedValue([{
      index: 0, operationId: "op-1", taskId: "t-1", errorCode: null, outcome: "confirmed",
    }]);
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks }}
        target={{ id: null, name: "云盘根目录" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onOpenTasks={vi.fn()} onClose={vi.fn()} />,
    );
    const add = screen.getByRole("button", { name: "云下载" });
    fireEvent.click(add);
    fireEvent.click(add);
    await waitFor(() => expect(createTasks).toHaveBeenCalledTimes(1));
    const first = createTasks.mock.calls[0]?.[0];
    expect(first?.requestId).toBeTruthy();
    expect(first?.lines?.[0]?.operationId).toBeTruthy();
  });

  it("CLIP-3c a failed create still lands on the result card with 添加失败", async () => {
    const createTasks = vi.fn().mockRejectedValue(new Error("network"));
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks }}
        target={{ id: null, name: "云盘根目录" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onOpenTasks={vi.fn()} onClose={vi.fn()} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    await waitFor(() => {
      expect(document.querySelector(".mp-clipboard-preview")).toHaveAttribute("data-phase", "result");
    });
    expect(document.querySelector(".mp-clipboard-preview-status")).toHaveTextContent("添加失败");
    expect(document.querySelector(".mp-clipboard-preview-status")).toHaveAttribute("data-failed", "true");
    // No thumbnail came back, so the card keeps its glyph fallback.
    expect(document.querySelector(".mp-clipboard-preview-image img")).toBeNull();
    expect(document.querySelector(".mp-clipboard-preview-glyph")).not.toBeNull();
  });

  it("CLIP-3c 高级添加 opens CloudCreateDialog with the magnet grant prefilled", async () => {
    const app = mountClipboardApp({ magnet: HIT });
    focusWindow();
    await flushPromises();
    fireEvent.click(await screen.findByRole("button", { name: "高级添加" }));
    const dialog = await screen.findByRole("dialog", { name: "粘贴链接或打开种子" });
    expect(dialog).toHaveTextContent("演示磁力链接");
    // The grant is prefilled for confirmation, never auto-submitted.
    expect(app.cloudPort.createTasks).not.toHaveBeenCalled();
    expect(app.cloudPort.readClipboardMagnet).not.toHaveBeenCalled();
  });

  it("cld_link_1d_add_submits_url_grant", async () => {
    // R-CLD3: every link kind now has 立即添加; non-magnet links submit as "url"
    // instead of only opening CloudCreateDialog.
    const ftpHit: ClipboardMagnetHit = {
      kind: "ftp",
      grantId: "grant-ftp-1",
      fingerprint: "c99265c8f5a2eac1",
      displayName: "files.example.org",
    };
    const app = mountClipboardApp({ magnet: ftpHit });
    await flushPromises();
    const dialog = screen.getByRole("dialog", { name: "保存到 PikPak" });
    expect(dialog).toBeInTheDocument();
    expect(screen.getByText("files.example.org")).toBeVisible();
    fireEvent.click(within(dialog).getByRole("button", { name: "云下载" }));
    await flushPromises();
    expect(vi.mocked(app.cloudPort.createTasks).mock.calls[0]?.[0].lines).toEqual([
      expect.objectContaining({ index: 0, kind: "url", grantId: "grant-ftp-1" }),
    ]);
  });

  it("CLIP-3a magnet dialog wins over a pending share and reveals it on close", async () => {
    const app = mountClipboardApp({ magnet: HIT, share: SHARE_HIT });
    focusWindow();
    await flushPromises();
    // CLIP-3a: the surfaces are modal dialogs, and only one is up at a time.
    expect(screen.queryByRole("dialog", { name: "保存到 PikPak" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "发现分享链接" })).not.toBeInTheDocument();
    expect(clipboardBars()).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() =>
      expect(screen.getByRole("dialog", { name: "发现分享链接" })).toBeInTheDocument());
    expect(screen.queryByRole("dialog", { name: "保存到 PikPak" })).not.toBeInTheDocument();
    // R-CLD1: the magnet hit arrives over the detector event, not a focus read;
    // share detection (CLIP-1) still polls on focus.
    expect(app.clipboardPort.subscribeLinkHit).toHaveBeenCalledTimes(1);
    expect(app.clipboardPort.readShare).toHaveBeenCalledTimes(1);
  });
});
