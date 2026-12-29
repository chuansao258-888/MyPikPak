import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  ClipPopupView,
  ClipboardShareCard,
  type ClipShareCardPort,
} from "../../src/features/clipboard";
import {
  CLIPBOARD_SHARE_INTERVAL_MS,
  useClipboardShareDetect,
} from "../../src/features/clipboard/hooks/useClipboardShareDetect";
import {
  PACK_FROM_SHARED_NAME,
  parseSharePaste,
  shareCodeFromMatchedUrl,
  shareHitKey,
  type ClipPopupShare,
} from "../../src/domain/clipboard";
import { zhCN } from "../../src/locales/zh-CN";

const HIT: ClipPopupShare = { grantId: "grant-share-a", hasPasscode: true };
const OTHER: ClipPopupShare = { grantId: "grant-share-b", hasPasscode: false };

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

function makeSharePort(overrides: Partial<ClipShareCardPort> = {}): ClipShareCardPort {
  return {
    openShare: vi.fn(async () => ({
      status: "ok" as const,
      title: "夏日旅行",
      itemCount: 128,
      sizeBytes: 2_469_606_195,
    })),
    saveShare: vi.fn(async () => ({
      savedCount: 128,
      targetPathLabel: PACK_FROM_SHARED_NAME,
      landedFolder: { id: "pf-1", name: PACK_FROM_SHARED_NAME },
      moveFailed: false,
    })),
    viewShare: vi.fn(async () => undefined),
    ...overrides,
  };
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
    let next: ClipPopupShare | null = HIT;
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
    clock += 10 * CLIPBOARD_SHARE_INTERVAL_MS;
    focus();
    await flush();
    expect(onFound).toHaveBeenCalledTimes(1);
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

  it("shareHitKey separates distinct grants", () => {
    expect(shareHitKey(HIT)).not.toBe(shareHitKey(OTHER));
    expect(shareHitKey(HIT)).toBe(shareHitKey({ ...HIT }));
  });

  it("parseSharePaste extracts link and passcode from pasted text", () => {
    expect(
      parseSharePaste("分享 https://mypikpak.com/s/DEMO42 提取码：ab12", zhCN.clipboard.sharePasscodeLabels),
    ).toEqual({
      code: "DEMO42",
      passcode: "ab12",
    });
    expect(
      parseSharePaste("https://evil.example/s/DEMO42 提取码：ab12", zhCN.clipboard.sharePasscodeLabels),
    ).toBeNull();
  });
});

describe("LC-115 clipboard share card", () => {
  it("lc115 the card asks for the password at once and never shows the code", async () => {
    const sharePort = makeSharePort({
      openShare: vi.fn(async () => ({ status: "passcode_required" as const })),
    });
    const { container } = render(
      <ClipboardShareCard
        share={{ grantId: "grant-secret-code", hasPasscode: false }}
        sessionId="s1"
        port={sharePort}
        onClose={vi.fn()}
        onOpenFolder={vi.fn()}
      />,
    );
    const input = await screen.findByLabelText("提取码");
    expect(input).toHaveFocus();
    expect(screen.getByText("需要提取码")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "转存到网盘" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "查看文件" })).toBeDisabled();
    expect(screen.getByText("保存位置")).toBeInTheDocument();
    expect(screen.getByText("Pack From Shared")).toBeInTheDocument();
    expect(container.textContent).not.toContain("grant-secret-code");
    expect(container.textContent).not.toContain("mypikpak.com");
  });

  it("lc115 enter in the password field saves", async () => {
    const onSave = vi.fn();
    const sharePort = makeSharePort({
      openShare: vi.fn(async () => ({ status: "passcode_required" as const })),
    });
    render(
      <ClipboardShareCard
        share={OTHER}
        sessionId="s1"
        port={sharePort}
        onSave={onSave}
        onClose={vi.fn()}
        onOpenFolder={vi.fn()}
      />,
    );
    const input = await screen.findByLabelText("提取码");
    fireEvent.change(input, { target: { value: "k7f2" } });
    expect(screen.getByRole("button", { name: "转存到网盘" })).toBeEnabled();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onSave).toHaveBeenCalledWith(expect.objectContaining({
      grantId: OTHER.grantId,
      passcode: "k7f2",
      stayInShared: true,
    }));
  });

  it("lc115 a wrong password keeps the text and says so", async () => {
    const sharePort = makeSharePort();
    render(
      <ClipboardShareCard
        share={OTHER}
        sessionId="s1"
        port={sharePort}
        initialState={{
          phase: "passcode",
          passcode: "bad1",
          passcodeError: zhCN.clipboard.sharePasscodeInvalid,
        }}
        onClose={vi.fn()}
        onOpenFolder={vi.fn()}
      />,
    );
    expect(screen.getByText("提取码不正确，请重新输入")).toBeInTheDocument();
    expect((screen.getByLabelText("提取码") as HTMLInputElement).value).toBe("bad1");
    expect(screen.getByLabelText("提取码")).toHaveFocus();
  });

  it("lc124 restored partial share card names both counts without re-reading", () => {
    const onOpenFolder = vi.fn();
    const sharePort = makeSharePort();
    const { container } = render(
      <ClipboardShareCard
        share={OTHER}
        sessionId="s1"
        port={sharePort}
        initialState={{
          phase: "partial",
          title: "夏日旅行",
          itemCount: 3,
          savedCount: 2,
          failedCount: 1,
          failureReason: zhCN.clipboard.shareSaveFailureReasons.drive_space_full,
          landedFolder: { id: "pf-1", name: PACK_FROM_SHARED_NAME },
        }}
        onClose={vi.fn()}
        onOpenFolder={onOpenFolder}
      />,
    );
    expect(sharePort.openShare).not.toHaveBeenCalled();
    expect(screen.getByText("夏日旅行")).toBeInTheDocument();
    expect(screen.getByText("已保存 2 项，1 项没有保存")).toBeInTheDocument();
    expect(screen.getByText(zhCN.clipboard.shareSaveFailureReasons.drive_space_full!)).toBeInTheDocument();
    const actions = container.querySelector(".mp-clipboard-card-actions") as HTMLElement;
    expect(within(actions).getByRole("button", { name: "查看文件夹" })).toBeInTheDocument();
    expect(within(actions).getByRole("button", { name: "关闭" })).toBeInTheDocument();
  });

  it("lc115 a saved share card hands over to onSave", async () => {
    const onSave = vi.fn();
    const sharePort = makeSharePort();
    render(
      <ClipboardShareCard
        share={OTHER}
        sessionId="s1"
        port={sharePort}
        onSave={onSave}
        onClose={vi.fn()}
        onOpenFolder={vi.fn()}
      />,
    );
    await screen.findByText("夏日旅行");
    fireEvent.click(screen.getByRole("button", { name: "转存到网盘" }));
    expect(onSave).toHaveBeenCalledWith(expect.objectContaining({
      grantId: OTHER.grantId,
      title: "夏日旅行",
      itemCount: 128,
    }));
  });

  it("lc115 view files hands the share to the main window", async () => {
    const onClose = vi.fn();
    const sharePort = makeSharePort();
    render(
      <ClipPopupView
        payload={{ sessionId: "s1", summary: false, items: [], share: OTHER }}
        sessionId="s1"
        port={{ createTasks: vi.fn(async () => []), linkPreview: vi.fn(async () => ({ preview: null, resourceStatus: "unknown" as const })) }}
        sharePort={sharePort}
        target={{ id: null, name: PACK_FROM_SHARED_NAME }}
        onTargetChange={vi.fn()}
        onClose={onClose}
      />,
    );
    await screen.findByText("夏日旅行");
    fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
    await waitFor(() => expect(sharePort.viewShare).toHaveBeenCalledWith({
      grantId: OTHER.grantId,
      expectedSessionId: "s1",
    }));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it("lc124_save_works_while_view_files_still_runs", async () => {
    const onSave = vi.fn();
    const onViewFiles = vi.fn();
    let viewed: () => void = () => undefined;
    const viewShare = vi.fn(() => new Promise<undefined>((resolve) => { viewed = () => resolve(undefined); }));
    render(
      <ClipboardShareCard share={OTHER} sessionId="s1" port={makeSharePort({ viewShare })}
        onSave={onSave} onViewFiles={onViewFiles} onClose={vi.fn()} onOpenFolder={vi.fn()} />,
    );
    await screen.findByText("夏日旅行");
    fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
    await waitFor(() => expect(viewShare).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole("button", { name: zhCN.clipboard.shareSaveAction }));
    expect(onSave).toHaveBeenCalledTimes(1);
    await act(async () => { viewed(); });
    expect(onViewFiles).not.toHaveBeenCalled();
  });

  it("lc115 a save in part names both numbers and stays open", async () => {
    vi.useFakeTimers();
    try {
      const onClose = vi.fn();
      const onOpenFolder = vi.fn();
      const sharePort = makeSharePort({
        saveShare: vi.fn(async () => ({
          savedCount: 2,
          failedCount: 1,
          unknownCount: 0,
          firstFailureCode: "drive_space_full",
          targetPathLabel: PACK_FROM_SHARED_NAME,
          landedFolder: { id: "pf-1", name: PACK_FROM_SHARED_NAME },
          moveFailed: false,
        })),
      });
      const { container } = render(
        <ClipboardShareCard
          share={OTHER}
          sessionId="s1"
          port={sharePort}
          onClose={onClose}
          onOpenFolder={onOpenFolder}
          initialState={{
            phase: "partial",
            title: "夏日旅行",
            itemCount: 3,
            savedCount: 2,
            failedCount: 1,
            failureReason: zhCN.clipboard.shareSaveFailureReasons.drive_space_full,
            landedFolder: { id: "pf-1", name: PACK_FROM_SHARED_NAME },
          }}
        />,
      );
      expect(screen.getByText("夏日旅行")).toBeInTheDocument();
      expect(screen.getByText("已保存 2 项，1 项没有保存")).toBeInTheDocument();
      const spaceFullReason = zhCN.clipboard.shareSaveFailureReasons.drive_space_full;
      expect(spaceFullReason).toBeTruthy();
      expect(screen.getByText(spaceFullReason!)).toBeInTheDocument();
      const actions = container.querySelector(".mp-clipboard-card-actions") as HTMLElement;
      expect(within(actions).getByRole("button", { name: "查看文件夹" })).toBeInTheDocument();
      expect(within(actions).getByRole("button", { name: "关闭" })).toBeInTheDocument();
      await act(async () => {
        vi.advanceTimersByTime(5_000);
      });
      expect(onClose).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("lc115 an unknown outcome offers no second save", async () => {
    const onOpenFolder = vi.fn();
    const sharePort = makeSharePort();
    const { container } = render(
      <ClipboardShareCard
        share={OTHER}
        sessionId="s1"
        port={sharePort}
        initialState={{
          phase: "unknown",
          title: "夏日旅行",
          itemCount: 128,
          landedFolder: null,
        }}
        onClose={vi.fn()}
        onOpenFolder={onOpenFolder}
      />,
    );
    expect(screen.getByText("不确定是否已保存")).toBeInTheDocument();
    expect(screen.getByText("请先到「Pack From Shared」看一下")).toBeInTheDocument();
    const actions = container.querySelector(".mp-clipboard-card-actions") as HTMLElement;
    expect(within(actions).queryByRole("button", { name: "重试" })).toBeNull();
    expect(within(actions).getByRole("button", { name: "关闭" })).toBeInTheDocument();
    fireEvent.click(within(actions).getByRole("button", { name: "查看文件夹" }));
    expect(onOpenFolder).toHaveBeenCalledWith(null, PACK_FROM_SHARED_NAME);
  });

  it("lc115 a share that cannot be read is read again and never saved", async () => {
    const openShare = vi.fn()
      .mockRejectedValueOnce({
        code: "network_failed",
        messageKey: "share.resolve_failed",
        retry: "manual",
      })
      .mockResolvedValueOnce({
        status: "ok" as const,
        title: "夏日旅行",
        itemCount: 128,
        sizeBytes: 2_469_606_195,
      });
    const saveShare = vi.fn();
    const viewShare = vi.fn().mockRejectedValueOnce({
      code: "network_failed",
      messageKey: "share.unknown_key",
      retry: "manual",
    });
    const sharePort = makeSharePort({ openShare, saveShare, viewShare });
    const { container } = render(
      <ClipboardShareCard
        share={OTHER}
        sessionId="s1"
        port={sharePort}
        onClose={vi.fn()}
        onOpenFolder={vi.fn()}
      />,
    );

    await screen.findByText("没能打开分享");
    expect(screen.getByText("无法读取该分享，请重试。")).toBeInTheDocument();
    expect(screen.queryByText("转存失败")).toBeNull();
    expect(screen.queryByText("保存位置")).toBeNull();
    const actions = container.querySelector(".mp-clipboard-card-actions") as HTMLElement;
    expect(within(actions).getByRole("button", { name: "重试" })).toBeInTheDocument();
    expect(within(actions).getByRole("button", { name: "关闭" })).toBeInTheDocument();

    fireEvent.click(within(actions).getByRole("button", { name: "重试" }));
    await screen.findByText("夏日旅行");
    expect(openShare).toHaveBeenCalledTimes(2);
    expect(saveShare).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
    await screen.findByText("请检查网络后重试");
    expect(screen.getByText("夏日旅行")).toBeInTheDocument();
    expect(screen.queryByText("转存失败")).toBeNull();
    expect(saveShare).not.toHaveBeenCalled();
  });
});
