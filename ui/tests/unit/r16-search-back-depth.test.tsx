import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";

const folderA: DriveEntry = {
  id: "folder-a",
  name: "旅行照片",
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: "2026-11-22T10:00:00Z",
  starred: false,
};

const folderB: DriveEntry = {
  id: "folder-b",
  name: "海岸与灯塔",
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: "2026-11-21T10:00:00Z",
  starred: false,
};

const leafFile: DriveEntry = {
  id: "file-1",
  name: "灯塔晨光.jpg",
  kind: "file",
  category: "image",
  sizeBytes: 1024,
  modifiedAt: "2026-11-20T10:00:00Z",
  starred: false,
};

function makeDrivePort(): DrivePort {
  return {
    listDirectory: vi.fn(async ({ parentId }) => {
      if (parentId === null) return { items: [folderA], nextCursor: null };
      if (parentId === "folder-a") return { items: [folderB], nextCursor: null };
      if (parentId === "folder-b") return { items: [leafFile], nextCursor: null };
      return { items: [], nextCursor: null };
    }),
    getEntry: vi.fn(),
  };
}

describe("FilesPage R16 search-origin back depth", () => {
  it("R16 backToSearch only at origin depth", async () => {
    const onBack = vi.fn();
    const onClear = vi.fn();
    const drivePort = makeDrivePort();

    render(
      <FilesPage
        sessionId="s1"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        navigateRequest={{
          token: 1,
          path: [
            { id: null, name: "全部文件" },
            { id: "folder-a", name: "旅行照片" },
          ],
        }}
        backToSearch={{ originFolderId: "folder-a", onBack, onClear }}
      />,
    );

    await screen.findByText("海岸与灯塔");
    expect(screen.getByRole("button", { name: "返回搜索结果" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "返回上一级" })).toBeNull();

    fireEvent.doubleClick(screen.getByText("海岸与灯塔"));
    await screen.findByText("灯塔晨光.jpg");
    expect(screen.queryByRole("button", { name: "返回搜索结果" })).toBeNull();
    expect(screen.getByRole("button", { name: "返回上一级" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "返回上一级" }));
    await screen.findByText("海岸与灯塔");
    expect(onClear).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "返回搜索结果" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "返回搜索结果" }));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it("clears search origin when navigating via breadcrumb above originFolderId", async () => {
    const onBack = vi.fn();
    const onClear = vi.fn();
    const drivePort = makeDrivePort();

    render(
      <FilesPage
        sessionId="s1"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        navigateRequest={{
          token: 1,
          path: [
            { id: null, name: "全部文件" },
            { id: "folder-a", name: "旅行照片" },
          ],
        }}
        backToSearch={{ originFolderId: "folder-a", onBack, onClear }}
      />,
    );

    await screen.findByText("海岸与灯塔");
    fireEvent.click(within(screen.getByRole("navigation", { name: "目录路径" })).getByRole("button", { name: "全部文件" }));
    await waitFor(() => expect(onClear).toHaveBeenCalledTimes(1));
  });

  it("supports root-reset origin (originFolderId = null) only at root", async () => {
    const onBack = vi.fn();
    const onClear = vi.fn();
    const drivePort = makeDrivePort();

    render(
      <FilesPage
        sessionId="s1"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        backToSearch={{ originFolderId: null, onBack, onClear }}
      />,
    );

    await screen.findByText("旅行照片");
    expect(screen.getByRole("button", { name: "返回搜索结果" })).toBeInTheDocument();

    fireEvent.doubleClick(screen.getByText("旅行照片"));
    await screen.findByText("海岸与灯塔");
    expect(screen.queryByRole("button", { name: "返回搜索结果" })).toBeNull();
    expect(screen.getByRole("button", { name: "返回上一级" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "返回上一级" }));
    await screen.findByText("旅行照片");
    expect(onClear).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "返回搜索结果" })).toBeInTheDocument();
  });
});
