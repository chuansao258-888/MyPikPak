import { act, fireEvent, renderHook, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useExternalMagnetHandoff } from "../../src/features/clipboard";
import type { ClipboardMagnetHit } from "../../src/domain/clipboard";
import { flushPromises, mountClipboardApp } from "./clipboard-app-harness";

const FIRST = {
  kind: "magnet" as const,
  grantId: "grant-external-1",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "外部磁力一",
};
const SECOND = {
  kind: "magnet" as const,
  grantId: "grant-external-2",
  fingerprint: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
  displayName: "外部磁力二",
};

beforeEach(() => {
  localStorage.clear();
});

describe("LNK-2 external magnet handoff", () => {
  it("lnk2_cold_start_opens_the_in_page_card_not_the_create_form", async () => {
    const app = mountClipboardApp({ pending: [FIRST] });
    await flushPromises();
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledExactlyOnceWith({
      expectedSessionId: "current",
    });
    const dialog = await screen.findByRole("dialog", { name: "保存到 PikPak" });
    expect(dialog).toHaveTextContent("外部磁力一");
    expect(screen.queryByRole("dialog", { name: "粘贴链接或打开种子" })).not.toBeInTheDocument();
    // Handed over for confirmation only, never auto-submitted.
    expect(app.cloudPort.createTasks).not.toHaveBeenCalled();
  });

  it("lnk2_one_card_at_a_time_and_takes_the_next_after_closing", async () => {
    const app = mountClipboardApp({ pending: [FIRST, SECOND] });
    await flushPromises();
    const dialog = await screen.findByRole("dialog", { name: "保存到 PikPak" });
    expect(dialog).toHaveTextContent("外部磁力一");
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() =>
      expect(screen.getByRole("dialog", { name: "保存到 PikPak" })).toHaveTextContent("外部磁力二"));
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledTimes(2);
    expect(app.cloudPort.createTasks).not.toHaveBeenCalled();
  });

  it("lnk2_event_while_busy_waits_for_the_card_to_close", async () => {
    let notify: (() => void) | undefined;
    const app = mountClipboardApp({
      pending: [FIRST, SECOND],
      subscribeExternalMagnet: (onReceived) => {
        notify = onReceived;
        return () => {
          notify = undefined;
        };
      },
    });
    await flushPromises();
    const dialog = await screen.findByRole("dialog", { name: "保存到 PikPak" });
    expect(dialog).toHaveTextContent("外部磁力一");

    // A second click while the card is open does not pop the next link.
    act(() => notify?.());
    await flushPromises();
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledTimes(1);
    expect(dialog).toHaveTextContent("外部磁力一");

    fireEvent.click(screen.getByRole("button", { name: "关闭" }));
    await waitFor(() =>
      expect(screen.getByRole("dialog", { name: "保存到 PikPak" })).toHaveTextContent("外部磁力二"));
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledTimes(2);
  });

  it("lnk2_next_link_waits_while_the_create_form_is_open", async () => {
    const app = mountClipboardApp({ pending: [FIRST, SECOND] });
    await flushPromises();
    await screen.findByRole("dialog", { name: "保存到 PikPak" });
    fireEvent.click(screen.getByRole("button", { name: "高级添加" }));
    const form = await screen.findByRole("dialog", { name: "粘贴链接或打开种子" });
    await flushPromises();
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog", { name: "保存到 PikPak" })).not.toBeInTheDocument();

    fireEvent.click(within(form).getByRole("button", { name: "取消" }));
    await waitFor(() =>
      expect(screen.getByRole("dialog", { name: "保存到 PikPak" })).toHaveTextContent("外部磁力二"));
  });

  it("lnk2_empty_queue_takes_nothing_and_opens_nothing", async () => {
    const app = mountClipboardApp({ pending: [] });
    await flushPromises();
    expect(app.clipboardPort.takePendingMagnet).toHaveBeenCalledOnce();
    expect(screen.queryByRole("dialog", { name: "保存到 PikPak" })).not.toBeInTheDocument();
    expect(screen.queryByRole("dialog", { name: "粘贴链接或打开种子" })).not.toBeInTheDocument();
  });

  it("lnk4_in_page_card_shows_the_remembered_folder_and_verifies_it", async () => {
    localStorage.setItem(
      `mypikpak:cloud-target:${encodeURIComponent("Synthetic")}`,
      JSON.stringify({ id: "folder-7", name: "电影收藏" }),
    );
    const app = mountClipboardApp({ pending: [FIRST] });
    await flushPromises();
    const dialog = await screen.findByRole("dialog", { name: "保存到 PikPak" });
    expect(dialog).toHaveTextContent("电影收藏");
    await waitFor(() => expect(app.drivePort.listFolders).toHaveBeenCalledWith({
      parentId: "folder-7",
      expectedSessionId: "current",
    }));
  });

  it("lnk4_in_page_card_falls_back_to_root_when_the_folder_is_gone", async () => {
    localStorage.setItem(
      `mypikpak:cloud-target:${encodeURIComponent("Synthetic")}`,
      JSON.stringify({ id: "gone", name: "旧目录" }),
    );
    const listFolders = vi.fn(async () => {
      throw { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
    });
    mountClipboardApp({ pending: [FIRST], listFolders });
    await flushPromises();
    const dialog = await screen.findByRole("dialog", { name: "保存到 PikPak" });
    await waitFor(() => expect(dialog).toHaveTextContent("根目录"));
    expect(localStorage.getItem(
      `mypikpak:cloud-target:${encodeURIComponent("Synthetic")}`,
    )).toBeNull();
  });

  it("lnk2_failed_take_goes_idle_without_a_retry_loop", async () => {
    let notify: (() => void) | undefined;
    const take = vi.fn()
      .mockRejectedValueOnce(new Error("ipc failed"))
      .mockResolvedValueOnce(FIRST);
    const onHit = vi.fn();
    renderHook(() => useExternalMagnetHandoff({
      enabled: true,
      sessionId: "s1",
      takePendingMagnet: take,
      subscribeExternalMagnet: (onReceived) => {
        notify = onReceived;
        return () => undefined;
      },
      onHit,
    }));
    await flushPromises();
    expect(take).toHaveBeenCalledTimes(1);
    expect(onHit).not.toHaveBeenCalled();
    await flushPromises();
    expect(take).toHaveBeenCalledTimes(1);
    expect(onHit).not.toHaveBeenCalled();

    act(() => notify?.());
    await waitFor(() => expect(onHit).toHaveBeenCalledExactlyOnceWith(FIRST));
  });

  it("lnk2_registration_callback_catches_a_link_after_the_first_take", async () => {
    const take = vi.fn()
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(FIRST);
    const onHit = vi.fn();
    renderHook(() => useExternalMagnetHandoff({
      enabled: true,
      sessionId: "s1",
      takePendingMagnet: take,
      subscribeExternalMagnet: (onReceived) => {
        queueMicrotask(onReceived);
        return () => undefined;
      },
      onHit,
    }));
    await waitFor(() => expect(onHit).toHaveBeenCalledExactlyOnceWith(FIRST));
    expect(take).toHaveBeenCalledTimes(2);
  });

  it("lnk2_result_while_a_card_opened_is_shown_after_it_closes", async () => {
    let resolveTake: ((hit: ClipboardMagnetHit | null) => void) | undefined;
    const take = vi.fn(() => new Promise<ClipboardMagnetHit | null>((resolve) => {
      resolveTake = resolve;
    }));
    const onHit = vi.fn();
    const { rerender } = renderHook(
      ({ busy }: { busy: boolean }) => useExternalMagnetHandoff({
        enabled: true,
        sessionId: "s1",
        busy,
        takePendingMagnet: take,
        onHit,
      }),
      { initialProps: { busy: false } },
    );
    await flushPromises();
    rerender({ busy: true });
    await act(async () => resolveTake?.(FIRST));
    expect(onHit).not.toHaveBeenCalled();
    rerender({ busy: false });
    expect(onHit).toHaveBeenCalledExactlyOnceWith(FIRST);
  });
});
