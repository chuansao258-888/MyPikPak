import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useCloudTarget } from "../../src/features/cloud-downloads";

const storageKey = (accountKey: string) =>
  `mypikpak:cloud-target:${encodeURIComponent(accountKey)}`;

beforeEach(() => {
  localStorage.clear();
});

describe("LNK-4 useCloudTarget", () => {
  it("lnk4_remembers_folder_per_account_and_reads_synchronously", () => {
    const first = renderHook(({ accountKey }: { accountKey: string }) => useCloudTarget(accountKey), {
      initialProps: { accountKey: "acct-a" },
    });
    expect(first.result.current.target).toEqual({ id: null, name: "根目录" });
    act(() => first.result.current.setTarget({ id: "folder-1", name: "电影" }));
    expect(JSON.parse(localStorage.getItem(storageKey("acct-a"))!)).toEqual({
      id: "folder-1",
      name: "电影",
    });
    first.unmount();

    const second = renderHook(({ accountKey }: { accountKey: string }) => useCloudTarget(accountKey), {
      initialProps: { accountKey: "acct-a" },
    });
    // Read on the first render, before any effect can settle.
    expect(second.result.current.target).toEqual({ id: "folder-1", name: "电影" });
    second.rerender({ accountKey: "acct-b" });
    expect(second.result.current.target).toEqual({ id: null, name: "根目录" });
  });

  it("lnk4_encodes_the_account_key_and_follows_storage_events", () => {
    const accountKey = "a b/演示@x";
    const { result } = renderHook(() => useCloudTarget(accountKey));
    act(() => result.current.setTarget({ id: "f2", name: "电视剧" }));
    expect(localStorage.getItem(storageKey(accountKey))).toContain("电视剧");
    expect(localStorage.getItem(`mypikpak:cloud-target:${accountKey}`)).toBeNull();

    act(() => {
      window.dispatchEvent(new StorageEvent("storage", {
        key: storageKey(accountKey),
        newValue: JSON.stringify({ id: "f3", name: "动画" }),
        storageArea: localStorage,
      }));
    });
    expect(result.current.target).toEqual({ id: "f3", name: "动画" });

    act(() => {
      window.dispatchEvent(new StorageEvent("storage", {
        key: storageKey(accountKey),
        newValue: null,
      }));
    });
    expect(result.current.target).toEqual({ id: null, name: "根目录" });
  });

  it("lnk4_folder_gone_falls_back_to_root_and_removes_the_key", async () => {
    localStorage.setItem(storageKey("acct-a"), JSON.stringify({ id: "gone", name: "旧目录" }));
    const { result } = renderHook(() => useCloudTarget("acct-a"));
    const listFolders = vi.fn(async () => {
      throw { code: "drive_not_found", messageKey: "drive.not_found", retry: "none" };
    });
    act(() => result.current.verifyTarget(listFolders, "s1"));
    await waitFor(() => expect(result.current.target).toEqual({ id: null, name: "根目录" }));
    expect(listFolders).toHaveBeenCalledExactlyOnceWith({
      parentId: "gone",
      expectedSessionId: "s1",
    });
    expect(localStorage.getItem(storageKey("acct-a"))).toBeNull();
  });

  it("lnk4_other_errors_and_existing_folders_change_nothing", async () => {
    localStorage.setItem(storageKey("acct-a"), JSON.stringify({ id: "kept", name: "保留" }));
    const { result } = renderHook(() => useCloudTarget("acct-a"));
    const network = vi.fn(async () => {
      throw { code: "network_failed", messageKey: "ipc.network_failed", retry: "manual" };
    });
    act(() => result.current.verifyTarget(network, "s1"));
    await waitFor(() => expect(network).toHaveBeenCalledOnce());
    expect(result.current.target).toEqual({ id: "kept", name: "保留" });
    expect(localStorage.getItem(storageKey("acct-a"))).not.toBeNull();

    const ok = vi.fn(async () => ({ items: [], nextCursor: null }));
    act(() => result.current.verifyTarget(ok, "s1"));
    await waitFor(() => expect(ok).toHaveBeenCalledOnce());
    expect(ok).toHaveBeenCalledWith({ parentId: "kept", expectedSessionId: "s1" });
    expect(result.current.target).toEqual({ id: "kept", name: "保留" });
    expect(localStorage.getItem(storageKey("acct-a"))).not.toBeNull();
  });
});
