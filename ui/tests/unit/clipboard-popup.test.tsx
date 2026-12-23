import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ClipPopupView } from "../../src/features/clipboard";
import type { ClipboardMagnetHit } from "../../src/domain/clipboard";

const MAGNET: ClipboardMagnetHit = {
  kind: "magnet",
  grantId: "grant-popup-1",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "演示磁力链接",
};
const TARGET = { id: null, name: "根目录" };

function payload(items: ClipboardMagnetHit[], summary = false) {
  return { sessionId: "s1", summary, items };
}

const CONFIRMED = [{
  index: 0,
  operationId: "op-1",
  taskId: "cloud-task-9",
  errorCode: null,
  outcome: "confirmed" as const,
  fileName: "海边纪录片.mkv",
  fileSize: 1073741824,
  thumbnailPreviewUrl: "http://mypikpak-thumb.localhost/abc",
}];

/** CLD-POP-3/LNK-3: a successful add shows the cover card, then closes itself. */
describe("CLD-POP popup window", () => {
  it("cld_pop_popup_add_closes_after_success", async () => {
    const createTasks = vi.fn().mockResolvedValue(CONFIRMED);
    const onClose = vi.fn();
    render(
      <ClipPopupView payload={payload([MAGNET])} sessionId="s1"
        target={TARGET} onTargetChange={vi.fn()}
        port={{ createTasks }} onClose={onClose} closeDelayMs={150} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));

    // The cover card comes from CloudAdmissionDto.thumbnailPreviewUrl.
    await waitFor(() => {
      expect(document.querySelector(".mp-clipboard-preview-image img")).toHaveAttribute(
        "src", "http://mypikpak-thumb.localhost/abc",
      );
    });
    expect(createTasks.mock.calls[0]?.[0].lines).toEqual([
      expect.objectContaining({ index: 0, kind: "magnet", grantId: "grant-popup-1" }),
    ]);
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1), { timeout: 2_000 });
  });

  it("cld_pop_popup_failure_stays_open_with_retry", async () => {
    const createTasks = vi.fn().mockRejectedValue(new Error("network"));
    const onClose = vi.fn();
    render(
      <ClipPopupView payload={payload([MAGNET])} sessionId="s1"
        target={TARGET} onTargetChange={vi.fn()}
        port={{ createTasks }} onClose={onClose} closeDelayMs={10} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    expect(await screen.findByText("添加失败", { selector: ".mp-clipboard-link-title" })).toBeTruthy();
    expect(screen.getByRole("status")).toHaveTextContent("请重试");
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(createTasks).toHaveBeenCalledTimes(2));
    // A retry keeps the window open until it succeeds or the user closes it.
    expect(onClose).not.toHaveBeenCalled();
  });

  it("cld_pop_all_link_kinds_have_add_now", async () => {
    const cases = [
      ["magnet", "magnet"],
      ["ed2k", "url"],
      ["thunder", "url"],
      ["ftp", "url"],
    ] as const;
    for (const [kind, expected] of cases) {
      const createTasks = vi.fn().mockResolvedValue([{ ...CONFIRMED[0], outcome: "confirmed" }]);
      const { unmount } = render(
        <ClipPopupView
          payload={payload([{ ...MAGNET, kind, grantId: `grant-${kind}` }])}
          sessionId="s1" target={TARGET} onTargetChange={vi.fn()}
          port={{ createTasks }} onClose={vi.fn()} closeDelayMs={10} />,
      );
      fireEvent.click(screen.getByRole("button", { name: "云下载" }));
      await waitFor(() => expect(createTasks).toHaveBeenCalledTimes(1));
      expect(createTasks.mock.calls[0]?.[0].lines).toEqual([
        expect.objectContaining({ kind: expected, grantId: `grant-${kind}` }),
      ]);
      unmount();
    }
  });
});
