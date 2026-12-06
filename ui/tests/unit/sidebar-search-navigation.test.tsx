// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { App } from "../../src/app";
import { drivePort, queuePort, sessionControl, sessionPort } from "./stage-i-behavior-helpers";
import { port as searchPort } from "./search-helpers";

it("src_b14_sidebar_navigation_clears_search", async () => {
  const user = userEvent.setup();
  const appSession = sessionControl();
  const search = searchPort({
    query: async () => ({
      items: [{
        id: "folder-1", name: "相册文件夹", kind: "folder", category: "folder",
        sizeBytes: null, modifiedAt: null, starred: false, parentId: null,
        locationLabel: "全部文件", matchedRanges: [],
      }],
      nextCursor: null,
      coverage: { source: "local", completeness: "complete", reason: null },
    }),
  });
  render(<App
    windowLabel="workspace"
    sessionPort={sessionPort()}
    sessionControl={appSession}
    drivePort={drivePort({
      getEntry: async ({ entryId }) => ({
        id: entryId, name: "相册文件夹", kind: "folder", category: "folder",
        sizeBytes: null, modifiedAt: null, starred: false,
        locationPath: [{ id: null, name: "全部文件" }], createdAt: null, folderStats: null,
      }),
    })}
    transferPort={queuePort([])}
    searchPort={search}
    trashPort={{ list: async () => ({ items: [], nextCursor: null, discoveredTotalCount: 0, scopeEpoch: 0 }) }}
    canListTrash
  />);
  appSession.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号 A" } });

  const field = await screen.findByRole("textbox", { name: "搜索云盘文件、文件夹" });
  const sidebar = within(screen.getByRole("navigation", { name: "主导航" }));
  const sidebarButton = (label: string) => sidebar.getByRole("button", { name: new RegExp(`^${label}$`) });
  const searchForHit = async () => {
    await user.click(field);
    await user.type(field, "海");
    await user.keyboard("{Enter}");
    await screen.findByRole("heading", { name: "“海” 的搜索结果" });
    await screen.findByRole("option", { name: /相册文件夹/ });
  };
  const expectCleared = async () => {
    await waitFor(() => expect(field).toHaveValue(""));
    expect(field).not.toHaveFocus();
    expect(field).toHaveAttribute("placeholder", "搜索云盘文件、文件夹");
    expect(document.querySelector(".mp-search-overlay")).toBeNull();
    expect(document.querySelector(".mp-search-results")).toBeNull();
  };

  for (const [label, destination] of [["全部文件", "全部文件"], ["传输", "传输"], ["回收站", "回收站"]] as const) {
    await searchForHit();
    await user.click(sidebarButton(label));
    if (destination !== "全部文件") await screen.findByRole("heading", { name: new RegExp(`^${destination}$`) });
    await expectCleared();
  }

  await searchForHit();
  await user.dblClick(screen.getByRole("option", { name: /相册文件夹/ }));
  await screen.findByRole("button", { name: "返回搜索结果" });
  expect(field).toHaveValue("海");
  await user.click(screen.getByRole("button", { name: "返回搜索结果" }));
  await screen.findByRole("heading", { name: "“海” 的搜索结果" });
  expect(field).toHaveValue("海");

  await user.click(sidebarButton("全部文件"));
  await expectCleared();
  await user.click(field);
  await user.type(field, "draft");
  await user.click(sidebarButton("全部文件"));
  await expectCleared();
});
