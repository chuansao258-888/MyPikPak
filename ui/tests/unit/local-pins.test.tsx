import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { drivePort, folder, doc, renderApp } from "./stage-i-behavior-helpers";
import type { LocalPin } from "../../src/features/files/state/types";

const pin: LocalPin = { entryId: folder.id, parentId: null, name: folder.name, entryKind: "folder", category: "folder", pinnedAt: 1 };
const root = { id: null, name: "全部文件" };

async function openPinnedPage() {
  fireEvent.click(await screen.findByRole("button", { name: "已固定" }));
  return screen.findByRole("region", { name: "已固定" });
}

it("pin_1c_sidebar_pins_navigate_and_unpin", async () => {
  const unpinEntry = vi.fn(async () => {});
  const listDirectory = vi.fn(async () => ({ items: [folder, doc], nextCursor: null }));
  renderApp({ drive: drivePort({ listDirectory, listPins: async () => [pin], unpinEntry, getEntry: async () => ({ ...folder, createdAt: null, folderStats: null, locationPath: [root] }) }) });
  const region = await openPinnedPage();
  // The sidebar keeps exactly one normal entry: no per-pin rows anywhere.
  expect(screen.getAllByRole("button", { name: "已固定" })).toHaveLength(1);
  expect(within(region).getByRole("option", { name: /旅行/ })).toBeInTheDocument();
  fireEvent.doubleClick(within(region).getByRole("option", { name: /旅行/ }));
  await waitFor(() => expect(listDirectory).toHaveBeenCalledWith(expect.objectContaining({ parentId: folder.id })));
  const again = await openPinnedPage();
  fireEvent.click(within(again).getByRole("button", { name: `取消固定 ${folder.name}` }));
  await waitFor(() => expect(unpinEntry).toHaveBeenCalledWith({ expectedSessionId: "session-1", entryId: folder.id }));
  await waitFor(() => expect(within(again).queryByRole("option")).not.toBeInTheDocument());
  expect(within(again).getByText("尚无固定的项目")).toBeInTheDocument();
  // PIN-1-R1: the entry survives on the last unpin so the empty state stays reachable.
  expect(screen.getAllByRole("button", { name: "已固定" })).toHaveLength(1);
});

it("pin_1d_in_folder_pinned_first_and_badge", async () => {
  const pinnedDoc: LocalPin = { ...pin, entryId: doc.id, name: doc.name, entryKind: "file", category: "doc" };
  renderApp({ drive: drivePort({ listPins: async () => [pinnedDoc], pinEntry: async () => {}, unpinEntry: async () => {} }) });
  await screen.findByRole("img", { name: "已固定" });
  expect(screen.getAllByRole("option")[0]).toHaveTextContent(doc.name);
  expect(screen.getByRole("img", { name: "已固定" }).querySelector("svg")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
  expect(screen.getAllByRole("option")[0]).toHaveTextContent(doc.name);
  expect(screen.getByRole("img", { name: "已固定" })).toBeInTheDocument();
});

it("pin_badge_visible_with_long_name_grid_and_list", async () => {
  const longFolder = { ...folder, name: "很长的文件夹名称".repeat(12) };
  const longPin = { ...pin, name: longFolder.name };
  renderApp({ drive: drivePort({ listPins: async () => [longPin], pinEntry: async () => {}, unpinEntry: async () => {} }, [longFolder]) });
  const badge = await screen.findByRole("img", { name: "已固定" });
  expect(badge.closest(".mp-file-card-name")).toBeNull();
  expect(badge.closest(".mp-file-card-thumb")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
  const rowBadge = screen.getByRole("img", { name: "已固定" });
  expect(rowBadge.closest(".mp-file-row-name")).toBeNull();
  expect(rowBadge.previousElementSibling).toHaveClass("mp-file-row-name");
  expect(rowBadge.querySelector("svg")).toBeInTheDocument();
});

it("pin_1e_context_menu_and_selection_bar_toggle", async () => {
  const pinEntry = vi.fn(async () => {}); const unpinEntry = vi.fn(async () => {});
  renderApp({ drive: drivePort({ listPins: async () => [], pinEntry, unpinEntry }) });
  expect(screen.queryByRole("button", { name: "已固定" })).not.toBeInTheDocument();
  const item = await screen.findByRole("option", { name: /旅行/ });
  fireEvent.contextMenu(item);
  fireEvent.click(await screen.findByRole("menuitem", { name: "固定" }));
  await screen.findByRole("button", { name: "已固定" });
  expect(screen.getAllByRole("button", { name: "已固定" })).toHaveLength(1);
  expect(pinEntry).toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: /^取消固定$/ }));
  await waitFor(() => expect(unpinEntry).toHaveBeenCalled());
});

it("pin_1f_missing_pinned_target_recovers_cleanly", async () => {
  const unpinEntry = vi.fn(async () => {});
  renderApp({ drive: drivePort({ listPins: async () => [pin], unpinEntry, getEntry: async () => { throw { code: "drive_not_found" }; } }) });
  const region = await openPinnedPage();
  fireEvent.keyDown(within(region).getByRole("option", { name: /旅行/ }), { key: "Enter" });
  await waitFor(() => expect(unpinEntry).toHaveBeenCalled());
  expect(await screen.findByText("固定的项目已不存在，正在移除固定。")).toBeInTheDocument();
  expect(await within(region).findByText("尚无固定的项目")).toBeInTheDocument();
  expect(screen.getAllByRole("button", { name: "已固定" })).toHaveLength(1);
});
