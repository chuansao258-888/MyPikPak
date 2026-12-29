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

/** LC-124 R6: the popup hands its order to the workspace and closes only after acceptance. */
describe("CLD-POP popup window (LC-124 R6)", () => {
  it("lc124_popup_hands_over_and_closes_only_after_ok", async () => {
    const onHandOver = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();
    render(
      <ClipPopupView
        payload={payload([MAGNET])}
        sessionId="s1"
        target={TARGET}
        onTargetChange={vi.fn()}
        port={{ createTasks: vi.fn() }}
        onHandOver={onHandOver}
        onClose={onClose}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));

    await waitFor(() => expect(onHandOver).toHaveBeenCalledTimes(1));
    expect(onHandOver).toHaveBeenCalledWith({
      expectedSessionId: "s1",
      targetFolderId: null,
      targetFolderName: "根目录",
      grantIds: ["grant-popup-1"],
    });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it("lc124_popup_refused_hand_over_stays_open_with_retry", async () => {
    const onHandOver = vi.fn().mockRejectedValue(new Error("refused"));
    const onClose = vi.fn();
    render(
      <ClipPopupView
        payload={payload([MAGNET])}
        sessionId="s1"
        target={TARGET}
        onTargetChange={vi.fn()}
        port={{ createTasks: vi.fn() }}
        onHandOver={onHandOver}
        onClose={onClose}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "云下载" }));
    expect(await screen.findByText("没能交给主窗口，请重试")).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(onHandOver).toHaveBeenCalledTimes(2));
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "重试" })).toBeTruthy();
  });

  it("lc124_all_link_kinds_hand_over_their_grants", async () => {
    const cases = ["magnet", "ed2k", "thunder", "ftp"] as const;
    for (const kind of cases) {
      const onHandOver = vi.fn().mockResolvedValue(undefined);
      const { unmount } = render(
        <ClipPopupView
          payload={payload([{ ...MAGNET, kind, grantId: `grant-${kind}` }])}
          sessionId="s1"
          target={TARGET}
          onTargetChange={vi.fn()}
          port={{ createTasks: vi.fn() }}
          onHandOver={onHandOver}
          onClose={vi.fn()}
        />,
      );
      fireEvent.click(screen.getByRole("button", { name: "云下载" }));
      await waitFor(() => expect(onHandOver).toHaveBeenCalledTimes(1));
      expect(onHandOver).toHaveBeenCalledWith(
        expect.objectContaining({ grantIds: [`grant-${kind}`] }),
      );
      unmount();
    }
  });
});
