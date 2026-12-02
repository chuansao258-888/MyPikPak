import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { drivePort, folder, doc, renderApp } from "./stage-i-behavior-helpers";
import type { LocalPin } from "../../src/features/files/state/types";

const pin: LocalPin = { entryId: folder.id, parentId: null, name: folder.name, entryKind: "folder", category: "folder", pinnedAt: 1 };
const root = { id: null, name: "全部文件" };

it("pin_1c_sidebar_pins_navigate_and_unpin", async () => {
  const unpinEntry = vi.fn(async () => {});
  const listDirectory = vi.fn(async () => ({ items: [folder, doc], nextCursor: null }));
  renderApp({ drive: drivePort({ listDirectory, listPins: async () => [pin], unpinEntry, getEntry: async () => ({ ...folder, createdAt: null, folderStats: null, locationPath: [root] }) }) });
  const section = await screen.findByRole("region", { name: "已固定" });
  fireEvent.click(within(section).getByRole("button", { name: folder.name }));
  await waitFor(() => expect(listDirectory).toHaveBeenCalledWith(expect.objectContaining({ parentId: folder.id })));
  fireEvent.click(within(section).getByRole("button", { name: `取消固定 ${folder.name}` }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "已固定" })).not.toBeInTheDocument());
  expect(unpinEntry).toHaveBeenCalledWith({ expectedSessionId: "session-1", entryId: folder.id });
});

it("pin_1d_in_folder_pinned_first_and_badge", async () => {
  const pinnedDoc: LocalPin = { ...pin, entryId: doc.id, name: doc.name, entryKind: "file", category: "doc" };
  renderApp({ drive: drivePort({ listPins: async () => [pinnedDoc], pinEntry: async () => {}, unpinEntry: async () => {} }) });
  await screen.findByRole("img", { name: "已固定" });
  expect(screen.getAllByRole("option")[0]).toHaveTextContent(doc.name);
  fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
  expect(screen.getAllByRole("option")[0]).toHaveTextContent(doc.name);
  expect(screen.getByRole("img", { name: "已固定" })).toBeInTheDocument();
});

it("pin_1e_context_menu_and_selection_bar_toggle", async () => {
  const pinEntry = vi.fn(async () => {}); const unpinEntry = vi.fn(async () => {});
  renderApp({ drive: drivePort({ listPins: async () => [], pinEntry, unpinEntry }) });
  const item = await screen.findByRole("option", { name: /旅行/ });
  fireEvent.contextMenu(item);
  fireEvent.click(await screen.findByRole("menuitem", { name: "固定" }));
  await screen.findByRole("region", { name: "已固定" });
  expect(pinEntry).toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: /^取消固定$/ }));
  await waitFor(() => expect(unpinEntry).toHaveBeenCalled());
});

it("pin_1f_missing_pinned_target_recovers_cleanly", async () => {
  const unpinEntry = vi.fn(async () => {});
  renderApp({ drive: drivePort({ listPins: async () => [pin], unpinEntry, getEntry: async () => { throw { code: "drive_not_found" }; } }) });
  const section = await screen.findByRole("region", { name: "已固定" });
  fireEvent.click(within(section).getByRole("button", { name: folder.name }));
  await waitFor(() => expect(unpinEntry).toHaveBeenCalled());
  expect(screen.queryByRole("region", { name: "已固定" })).not.toBeInTheDocument();
  expect(await screen.findByText("固定的项目已不存在，正在移除固定。")).toBeInTheDocument();
});
