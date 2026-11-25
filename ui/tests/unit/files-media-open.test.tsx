import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import {
  canOpenMediaEntry,
  FilesPage,
  type DriveEntry,
  type DrivePort,
} from "../../src/features/files";

const entries: DriveEntry[] = [
  {
    id: "img-1",
    name: "海岸日出.jpg",
    kind: "file",
    category: "image",
    sizeBytes: 1024,
    modifiedAt: "2026-11-22T10:00:00Z",
    starred: false,
  },
  {
    id: "vid-1",
    name: "海边日记.mp4",
    kind: "file",
    category: "video",
    sizeBytes: 2048,
    modifiedAt: "2026-11-22T09:00:00Z",
    starred: false,
  },
  {
    id: "aud-1",
    name: "海浪环境声.mp3",
    kind: "file",
    category: "audio",
    sizeBytes: 512,
    modifiedAt: "2026-11-22T08:00:00Z",
    starred: false,
  },
  {
    id: "doc-1",
    name: "拍摄清单.pdf",
    kind: "file",
    category: "doc",
    sizeBytes: 256,
    modifiedAt: "2026-11-22T07:00:00Z",
    starred: false,
  },
  {
    id: "dir-1",
    name: "旅行照片",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-22T06:00:00Z",
    starred: false,
  },
];

describe("canOpenMediaEntry and FilesPage media open (M8-R92)", () => {
  it("enables media open for image, video, and audio files only when onOpenMedia is provided", () => {
    const handler = vi.fn();
    for (const cat of ["image", "video", "audio"]) {
      expect(canOpenMediaEntry({ kind: "file", category: cat }, handler)).toBe(true);
      expect(canOpenMediaEntry({ kind: "file", category: cat }, undefined)).toBe(false);
    }
    for (const cat of ["doc", "archive", "other", "folder"]) {
      expect(canOpenMediaEntry({ kind: "file", category: cat }, handler)).toBe(false);
    }
    expect(canOpenMediaEntry({ kind: "folder", category: "video" }, handler)).toBe(false);
  });

  it("opens image, video, and audio via double click, Enter, and context menu, while skipping doc", async () => {
    const originalWidth = window.innerWidth;
    window.innerWidth = 1440;
    onTestFinished(() => { window.innerWidth = originalWidth; });
    const user = userEvent.setup();
    const onOpenMedia = vi.fn();
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: entries, nextCursor: null })),
    };

    render(
      <FilesPage
        sessionId="s1"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        onOpenMedia={onOpenMedia}
      />,
    );

    const video = await screen.findByRole("option", { name: /海边日记\.mp4/ });
    await user.dblClick(video);
    expect(onOpenMedia).toHaveBeenNthCalledWith(1, { id: "vid-1", name: "海边日记.mp4", category: "video" });

    const audio = screen.getByRole("option", { name: /海浪环境声\.mp3/ });
    audio.focus();
    await user.keyboard("{Enter}");
    expect(onOpenMedia).toHaveBeenNthCalledWith(2, { id: "aud-1", name: "海浪环境声.mp3", category: "audio" });

    fireEvent.contextMenu(video, { clientX: 120, clientY: 120 });
    await user.click(await screen.findByRole("menuitem", { name: "打开" }));
    expect(onOpenMedia).toHaveBeenNthCalledWith(3, { id: "vid-1", name: "海边日记.mp4", category: "video" });

    const doc = screen.getByRole("option", { name: /拍摄清单\.pdf/ });
    await user.dblClick(doc);
    fireEvent.contextMenu(doc, { clientX: 120, clientY: 120 });
    expect(screen.queryByRole("menuitem", { name: "打开" })).not.toBeInTheDocument();
    expect(onOpenMedia).toHaveBeenCalledTimes(3);
  });

  it("does not open media when onOpenMedia is absent", async () => {
    const originalWidth = window.innerWidth;
    window.innerWidth = 1440;
    onTestFinished(() => { window.innerWidth = originalWidth; });
    const user = userEvent.setup();
    const onOpenArchive = vi.fn();
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: entries, nextCursor: null })),
    };

    render(
      <FilesPage
        sessionId="s1"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        onOpenArchive={onOpenArchive}
      />,
    );

    const video = await screen.findByRole("option", { name: /海边日记\.mp4/ });
    await user.dblClick(video);
    expect(onOpenArchive).toHaveBeenCalledWith({ id: "vid-1", name: "海边日记.mp4" });
  });
});
