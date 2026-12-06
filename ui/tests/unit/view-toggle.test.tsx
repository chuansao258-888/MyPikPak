// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { expect, it, vi } from "vitest";
import { ContentHeaderTools } from "../../src/components/ContentHeader";
import "../../src/components/styles/tokens.css";
import "../../src/components/styles/index.css";
import { TrashPage, type TrashPort } from "../../src/features/trash";

function FilesToggleFixture() {
  const [viewMode, setViewMode] = useState<"grid" | "list">("grid");
  return <ContentHeaderTools viewMode={viewMode} labels={{
    title: "全部文件", breadcrumbNavLabel: "路径", collapsedAncestorsLabel: "上级目录",
    collapsedMenuLabel: "上级目录", gridViewLabel: "网格视图", listViewLabel: "列表视图",
  }} onChangeViewMode={setViewMode} />;
}

it("ru_09_files_and_trash_view_toggles_share_structure_and_pressed_colours", async () => {
  const list: TrashPort["list"] = async () => ({
    items: [], nextCursor: null, discoveredTotalCount: 0, scopeEpoch: 0,
  });
  render(<>
    <FilesToggleFixture />
    <TrashPage sessionId="s" trashPort={{ list, issueConfirmation: vi.fn() }}
      listFolders={vi.fn()} onSessionChanged={vi.fn()} />
  </>);

  await waitFor(() => expect(screen.getAllByRole("group", { name: "网格视图 / 列表视图" })).toHaveLength(2));
  const [files, trash] = screen.getAllByRole("group", { name: "网格视图 / 列表视图" });
  fireEvent.click(within(trash!).getByRole("button", { name: "网格视图" }));
  const verifySameToggle = () => {
    expect(trash!.innerHTML).toBe(files!.innerHTML);
    for (const label of ["网格视图", "列表视图"]) {
      const filesButton = within(files!).getByRole("button", { name: label });
      const trashButton = within(trash!).getByRole("button", { name: label });
      expect(trashButton.className).toBe(filesButton.className);
      expect(getComputedStyle(trashButton).color).toBe(getComputedStyle(filesButton).color);
      expect(trashButton.getAttribute("aria-pressed")).toBe(filesButton.getAttribute("aria-pressed"));
    }
  };

  verifySameToggle();
  fireEvent.click(within(trash!).getByRole("button", { name: "列表视图" }));
  fireEvent.click(within(files!).getByRole("button", { name: "列表视图" }));
  verifySameToggle();
  fireEvent.click(within(trash!).getByRole("button", { name: "网格视图" }));
  fireEvent.click(within(files!).getByRole("button", { name: "网格视图" }));
  verifySameToggle();
});
