// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ClipPopupPayload } from "../../src/domain/clipboard";

const harness = vi.hoisted(() => ({
  listFolders: vi.fn(async () => ({
    items: Array.from({ length: 8 }, (_, index) => ({ id: `f${index + 1}`, name: `文件夹 ${index + 1}` })),
    nextCursor: null,
  })),
  createTasks: vi.fn(async () => []),
  close: vi.fn(),
  openMain: vi.fn(async () => undefined),
  payload: null as ClipPopupPayload | null,
}));

vi.mock("../../src/ipc/clipboardAdapter", () => ({
  createClipPopupAdapter: () => ({
    load: async () => harness.payload
      ? { payload: harness.payload, sessionId: "s1", accountKey: "acct-a" }
      : null,
    createTasks: harness.createTasks,
    listFolders: harness.listFolders,
    openMain: harness.openMain,
    subscribePayloadUpdated: () => () => undefined,
    close: harness.close,
  }),
}));

import { ClipPopupApp } from "../../src/app/ClipPopupApp";

const PAYLOAD: ClipPopupPayload = {
  sessionId: "s1",
  summary: false,
  items: [{
    kind: "magnet",
    grantId: "g1",
    fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
    displayName: "演示磁力",
  }],
};
const STORAGE_KEY = `mypikpak:cloud-target:${encodeURIComponent("acct-a")}`;

beforeEach(() => {
  localStorage.clear();
  harness.payload = PAYLOAD;
  harness.listFolders.mockClear();
  harness.listFolders.mockImplementation(async () => ({
    items: Array.from({ length: 8 }, (_, index) => ({ id: `f${index + 1}`, name: `文件夹 ${index + 1}` })),
    nextCursor: null,
  }));
  harness.createTasks.mockClear();
});

afterEach(cleanup);

describe("LNK-3/LNK-4 popup target and folder picker", () => {
  it("lnk4_popup_shows_remembered_folder_and_checks_it_once", async () => {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ id: "folder-9", name: "电影收藏" }));
    render(<ClipPopupApp />);
    expect(await screen.findByText("云下载位置")).toBeTruthy();
    expect(screen.getByText("电影收藏")).toBeTruthy();
    await waitFor(() => expect(harness.listFolders).toHaveBeenCalledExactlyOnceWith({
      parentId: "folder-9",
      expectedSessionId: "s1",
    }));
  });

  it("lnk4_missing_folder_falls_back_to_root_and_removes_key", async () => {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ id: "gone", name: "已删除" }));
    harness.listFolders.mockRejectedValueOnce({
      code: "drive_not_found", messageKey: "drive.not_found", retry: "none",
    });
    render(<ClipPopupApp />);
    expect(await screen.findByText("已删除")).toBeTruthy();
    await waitFor(() => expect(screen.getByText("根目录")).toBeTruthy());
    expect(localStorage.getItem(STORAGE_KEY)).toBeNull();
  });

  it("lnk3_popup_folder_picker_fills_the_window_without_search", async () => {
    render(<ClipPopupApp />);
    await screen.findByText("云下载位置");
    fireEvent.click(screen.getByRole("button", { name: "修改" }));
    const picker = await screen.findByRole("dialog", { name: "选择云下载位置" });
    expect(picker.className).toContain("mp-folder-picker--sheet");
    // The popup may not search: FolderPickerDialog hides the search box without a search function.
    expect(screen.queryByRole("textbox")).toBeNull();
    await waitFor(() => expect(screen.getByText("文件夹 1")).toBeTruthy());
    fireEvent.click(screen.getByText("文件夹 2"));
    fireEvent.click(screen.getByRole("button", { name: "下载到此处" }));
    await waitFor(() =>
      expect(document.querySelector(".mp-clipboard-target-name")?.textContent).toBe("文件夹 2"));
    expect(JSON.parse(localStorage.getItem(STORAGE_KEY)!)).toEqual({ id: "f2", name: "文件夹 2" });
  });
});
