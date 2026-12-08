import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DriveDetails } from "../../src/features/files/DriveDetails";
import type { DriveEntry, DriveEntryDetail } from "../../src/features/files/state/types";

beforeEach(() => {
  (HTMLDialogElement.prototype as unknown as { showModal: (this: HTMLDialogElement) => void }).showModal = function showModal(this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  (HTMLDialogElement.prototype as unknown as { close: (this: HTMLDialogElement) => void }).close = function close(this: HTMLDialogElement) {
    this.removeAttribute("open");
  };
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const NOW = () => new Date("2026-11-28T15:00:00Z");

function makeFolderEntry(overrides: Partial<DriveEntry> = {}): DriveEntry {
  return {
    id: "dir-1",
    name: "旅行照片",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-28T10:30:00Z",
    starred: false,
    ...overrides,
  };
}

function makeFileEntry(overrides: Partial<DriveEntry> = {}): DriveEntry {
  return {
    id: "file-1",
    name: "海边日记.mp4",
    kind: "file",
    category: "video",
    sizeBytes: 1536,
    modifiedAt: "2026-11-28T10:30:00Z",
    starred: false,
    ...overrides,
  };
}

it("r70_folder_details_template_and_aggregate_size renders fixed core rows while loading, then fills the descendant size", () => {
  const initial = makeFolderEntry();
  const { rerender } = render(
    <DriveDetails
      result={null}
      initialEntry={initial}
      previewUrl="blob:folder-preview"
      now={NOW}
      close={vi.fn()}
      retry={vi.fn()}
      navigate={vi.fn()}
    />,
  );
  expect(screen.getByText("旅行照片")).toBeTruthy();
  // UI-R70a: the core row template is present before the detail resolves.
  expect(screen.getByText("文件位置")).toBeTruthy();
  expect(screen.getByText("类型")).toBeTruthy();
  expect(screen.getByText("大小")).toBeTruthy();
  expect(screen.getByText("创建时间")).toBeTruthy();
  expect(screen.getByText("修改时间")).toBeTruthy();
  // Subtitle and the folder size row both read 统计中… while pending.
  expect(screen.getAllByText("统计中…").length).toBe(2);
  expect(document.querySelectorAll(".mp-detail-skeleton").length).toBe(2);
  expect(document.querySelector(".mp-detail-folder-preview")?.getAttribute("src")).toBe("blob:folder-preview");

  const detail: DriveEntryDetail = {
    ...initial,
    locationPath: [
      { id: null, name: "全部文件" },
      { id: "parent-1", name: "相册" },
    ],
    createdAt: "2026-11-01T08:15:00Z",
    folderStats: {
      folderCount: 2,
      fileCount: 5,
      totalSizeBytes: 2048,
      partial: false,
    },
    addSource: null,
    sourceLink: null,
  };

  rerender(
    <DriveDetails
      result={{ data: detail }}
      initialEntry={initial}
      previewUrl="blob:folder-preview"
      now={NOW}
      close={vi.fn()}
      retry={vi.fn()}
      navigate={vi.fn()}
    />,
  );

  expect(screen.getByText("7 个项目")).toBeTruthy();
  expect(screen.getByText("类型")).toBeTruthy();
  expect(screen.getByText("创建时间")).toBeTruthy();
  expect(screen.getByText("2026/11/01 16:15")).toBeTruthy();
  // UI-R70b: the folder size row shows the descendant aggregate (2048 B), not the
  // meaningless directory metadata size that UX-09 removed.
  expect(screen.getByText("大小")).toBeTruthy();
  expect(screen.getByText("2.0 KB")).toBeTruthy();
  expect(document.querySelectorAll(".mp-detail-skeleton").length).toBe(0);
  expect(screen.getByText("文件位置")).toBeTruthy();
  expect(screen.getByRole("button", { name: "相册" })).toBeTruthy();
  expect(screen.queryByText("添加来源")).toBeNull();
  expect(screen.queryByText("资源链接")).toBeNull();
});

it("r70_folder_size_partial_prefix marks an incomplete index sum with 约", () => {
  const initial = makeFolderEntry();
  const detail: DriveEntryDetail = {
    ...initial,
    locationPath: [{ id: null, name: "全部文件" }],
    createdAt: null,
    folderStats: { folderCount: 0, fileCount: 3, totalSizeBytes: 1536, partial: true },
    addSource: null,
    sourceLink: null,
  };
  render(
    <DriveDetails
      result={{ data: detail }}
      initialEntry={initial}
      now={NOW}
      close={vi.fn()}
      retry={vi.fn()}
      navigate={vi.fn()}
    />,
  );
  expect(screen.getByText("约 1.5 KB")).toBeTruthy();
  expect(screen.getByText("约 3+ 个项目")).toBeTruthy();
});

it("r70_file_template_fills_known_values_instantly and keeps optional rows hidden while loading", () => {
  const initial = makeFileEntry();
  render(
    <DriveDetails
      result={null}
      initialEntry={initial}
      now={NOW}
      close={vi.fn()}
      retry={vi.fn()}
      navigate={vi.fn()}
    />,
  );
  expect(screen.getByText("文件位置")).toBeTruthy();
  expect(screen.getByText("类型")).toBeTruthy();
  expect(screen.getByText("文件")).toBeTruthy();
  // File size and modified time come from the local entry immediately.
  expect(screen.getByText("1.5 KB")).toBeTruthy();
  expect(screen.getByText("修改时间")).toBeTruthy();
  // Location and created time are still pending → skeletons; optional rows absent.
  expect(document.querySelectorAll(".mp-detail-skeleton").length).toBe(2);
  expect(screen.queryByText("添加来源")).toBeNull();
  expect(screen.queryByText("资源链接")).toBeNull();
});

it("renders file layout with source rows, omits empty rows, navigates location, and copies link", async () => {
  const navigate = vi.fn();
  const close = vi.fn();
  const onNotify = vi.fn();
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });

  const detail: DriveEntryDetail = {
    ...makeFileEntry(),
    locationPath: [{ id: null, name: "全部文件" }],
    createdAt: null,
    folderStats: null,
    addSource: "cloud-download",
    sourceLink: "magnet:?xt=urn:btih:abcdef",
  };

  render(
    <DriveDetails
      result={{ data: detail }}
      thumbnailUrl="blob:file-thumb"
      onNotify={onNotify}
      now={NOW}
      close={close}
      retry={vi.fn()}
      navigate={navigate}
    />,
  );

  expect(document.querySelector(".mp-detail-thumb-img")?.getAttribute("src")).toBe("blob:file-thumb");
  expect(screen.getByText("1.5 KB")).toBeTruthy();
  expect(screen.getByText("创建时间")).toBeTruthy();
  expect(screen.getByText("大小")).toBeTruthy();
  expect(screen.getByText("修改时间")).toBeTruthy();
  expect(screen.getByText("添加来源")).toBeTruthy();
  expect(screen.getByText("cloud-download")).toBeTruthy();
  expect(screen.getByText("资源链接")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "复制链接" }));
  await waitFor(() => {
    expect(writeText).toHaveBeenCalledWith("magnet:?xt=urn:btih:abcdef");
    expect(onNotify).toHaveBeenCalledWith("已复制链接", "check");
  });

  writeText.mockRejectedValueOnce(new Error("denied"));
  fireEvent.click(screen.getByRole("button", { name: "复制链接" }));
  await waitFor(() => {
    expect(onNotify).toHaveBeenCalledWith("复制失败", "alert");
  });

  fireEvent.click(screen.getByRole("button", { name: "根目录" }));
  expect(navigate).toHaveBeenCalledWith([{ id: null, name: "全部文件" }]);
  await waitFor(() => {
    expect(close).toHaveBeenCalledOnce();
  });
});
