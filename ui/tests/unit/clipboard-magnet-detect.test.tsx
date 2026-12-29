import { fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  CLIPBOARD_MAGNET_INTERVAL_MS,
  ClipboardMagnetDialog,
  useClipboardMagnetDetect,
} from "../../src/features/clipboard";
import type { ClipPopupShare, ClipboardMagnetHit } from "../../src/domain/clipboard";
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
const SHARE_HIT: ClipPopupShare = {
  grantId: "grant-share-1",
  hasPasscode: false,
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
        onOpenAdvanced={onOpenAdvanced} onSubmit={vi.fn()} onClose={onClose} />,
    );
    const dialog = screen.getByRole("dialog", { name: "保存到 PikPak" });
    expect(dialog).toHaveClass("mp-clipboard-magnet-dialog");
    const card = dialog.querySelector(".mp-clipboard-preview");
    expect(card).toHaveAttribute("data-phase", "confirm");
    expect(card).toHaveTextContent("演示磁力链接");
    expect(card).toHaveTextContent("a1b2c3d4");
    expect(dialog.textContent).not.toContain("magnet:");
    expect(screen.getByRole("button", { name: "云下载" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "高级添加" }));
    expect(onOpenAdvanced).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("LC-124 云下载 hands the target to onSubmit without waiting inside the dialog", () => {
    const onSubmit = vi.fn();
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks: vi.fn() }}
        target={{ id: "folder-7", name: "影视" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onSubmit={onSubmit} onClose={vi.fn()} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ id: "folder-7", name: "影视" });
  });

  it("LC-124 restored failed card shows 添加失败 and retries via onSubmit", () => {
    const onSubmit = vi.fn();
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks: vi.fn() }}
        target={{ id: "f-movies", name: "影视" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onSubmit={onSubmit} onClose={vi.fn()}
        initialOutcome={{
          phase: "result",
          admission: {
            index: 0, operationId: "op-1", taskId: null, errorCode: "drive_space_full",
            outcome: "failed", fileName: null, fileSize: null, thumbnailPreviewUrl: null,
          },
          failed: true,
          errorCode: "drive_space_full",
        }} />,
    );
    const dialog = screen.getByRole("dialog", { name: "添加失败" });
    expect(dialog.querySelector(".mp-clipboard-preview")).toHaveAttribute("data-phase", "result");
    expect(dialog.querySelector(".mp-clipboard-preview-status")).toHaveTextContent("添加失败");
    expect(dialog.querySelector(".mp-clipboard-preview-status")).toHaveAttribute("data-failed", "true");
    expect(dialog.textContent).not.toContain("magnet:");
    expect(within(dialog).getByText("影视")).toBeVisible();
    expect(screen.getByText("云盘空间不足")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ id: "f-movies", name: "影视" });
  });

  it("LC-124 restored unknown card offers reconcile instead of retry", () => {
    const onReconcile = vi.fn();
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks: vi.fn() }}
        target={{ id: "f-inbox", name: "收件箱" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onSubmit={vi.fn()} onReconcile={onReconcile} onClose={vi.fn()}
        initialOutcome={{
          phase: "result",
          admission: {
            index: 0, operationId: "op-u1", taskId: null, errorCode: "outcome_unknown",
            outcome: "outcome_unknown", fileName: null, fileSize: null, thumbnailPreviewUrl: null,
          },
          failed: false,
          errorCode: "outcome_unknown",
        }} />,
    );
    const dialog = screen.getByRole("dialog");
    expect(dialog.querySelector(".mp-clipboard-preview")).toHaveAttribute("data-phase", "result");
    expect(dialog.querySelector(".mp-clipboard-preview-status")).toHaveTextContent("待确认");
    expect(within(dialog).getByText("收件箱")).toBeVisible();
    expect(screen.queryByRole("button", { name: "重试" })).toBeNull();
    const reconcileButton = screen.getByRole("button", { name: "核对状态" });
    expect(reconcileButton).toBeEnabled();
    fireEvent.click(reconcileButton);
    expect(onReconcile).toHaveBeenCalledExactlyOnceWith("op-u1");
  });

  it("LC-124 keyboard Escape closes a restored failed magnet dialog", () => {
    const onClose = vi.fn();
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1" port={{ createTasks: vi.fn() }}
        target={{ id: null, name: "云盘根目录" }} onTargetChange={vi.fn()}
        onOpenAdvanced={vi.fn()} onSubmit={vi.fn()} onClose={onClose}
        initialOutcome={{
          phase: "result",
          admission: {
            index: 0, operationId: "op-2", taskId: null, errorCode: "network_failed",
            outcome: "failed", fileName: null, fileSize: null, thumbnailPreviewUrl: null,
          },
          failed: true,
          errorCode: "network_failed",
        }} />,
    );
    const dialog = screen.getByRole("dialog");
    expect(screen.getByText("网络连接失败")).toBeVisible();
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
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
    expect(screen.queryByRole("dialog", { name: "转存分享" })).not.toBeInTheDocument();
    expect(clipboardBars()).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() =>
      expect(screen.getByRole("dialog", { name: "转存分享" })).toBeInTheDocument());
    expect(screen.queryByRole("dialog", { name: "保存到 PikPak" })).not.toBeInTheDocument();
    // R-CLD1: the magnet hit arrives over the detector event, not a focus read;
    // share detection (LC-115 R2) keeps focus read as a fallback.
    expect(app.clipboardPort.subscribeLinkHit).toHaveBeenCalledTimes(1);
    expect(app.clipboardPort.readShare).toHaveBeenCalledTimes(1);
  });

  it("SR-3 delivers late save orders once even when onSaveOrder changes identity before resolution", async () => {
    const { useClipboardWorkflow } = await import("../../src/app/hooks/useClipboardWorkflow");
    type SaveOrder = import("../../src/domain/clipboard").ClipPopupSaveOrder;
    let resolveOrders!: (orders: SaveOrder[]) => void;
    const takeSaveOrders = vi.fn(() => new Promise<SaveOrder[]>((resolve) => {
      resolveOrders = resolve;
    }));
    const clipboardPort = {
      readShare: vi.fn(),
      detectMagnet: vi.fn(),
      takePendingMagnet: vi.fn(async () => null),
      subscribeExternalMagnet: vi.fn(() => () => undefined),
      takeSaveOrders,
      subscribeSaveOrder: vi.fn(() => () => undefined),
    };
    const firstCb = vi.fn();
    const secondCb = vi.fn();
    const order: SaveOrder = {
      kind: "links",
      sessionId: "s1",
      items: [HIT],
      targetFolderId: "f1",
      targetFolderName: "影视",
    };

    const { rerender } = renderHook(
      ({ onSaveOrder }) => useClipboardWorkflow({
        enabled: true,
        sessionId: "s1",
        clipboardPort,
        clipboardShare: false,
        clipboardMagnet: false,
        canCreateCloud: true,
        cloudCreateOpen: false,
        appendCloudGrant: vi.fn(),
        onSaveOrder,
      }),
      { initialProps: { onSaveOrder: firstCb } },
    );

    // Rerender with a brand new callback identity before the port resolves.
    rerender({ onSaveOrder: secondCb });
    resolveOrders([order]);
    await flushPromises();

    expect(takeSaveOrders).toHaveBeenCalledTimes(1);
    expect(firstCb).not.toHaveBeenCalled();
    expect(secondCb).toHaveBeenCalledExactlyOnceWith(order);
  });
});
