import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import {
  canOpenMediaEntry,
  resolveEntryOpenAction,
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
  it("LC-41 opens the viewer decision for every file category except folders and archives", () => {
    for (const cat of ["image", "video", "audio", "doc", "other"]) {
      expect(resolveEntryOpenAction({ kind: "file", category: cat, name: `x.${cat}` })).toBe("viewer");
    }
    expect(resolveEntryOpenAction({ kind: "file", category: "doc", name: "拍摄清单.pdf" })).toBe("viewer");
    expect(resolveEntryOpenAction({ kind: "file", category: "other", name: "data.bin" })).toBe("viewer");
    expect(resolveEntryOpenAction({ kind: "file", category: "doc", name: "字幕.srt" })).toBe("viewer");
    expect(resolveEntryOpenAction({ kind: "file", category: "archive", name: "归档包.zip" })).toBe("archive");
    expect(resolveEntryOpenAction({ kind: "file", category: "other", name: "种子.torrent" })).toBe("viewer");
    expect(resolveEntryOpenAction({ kind: "folder", category: "folder", name: "文件夹" })).toBe("folder");
  });

  it("VWR-B05 holds for every file: viewer open is enabled for any non-archive file", () => {
    const handler = vi.fn();
    for (const cat of ["image", "video", "audio", "doc", "other"]) {
      expect(canOpenMediaEntry({ kind: "file", category: cat, name: `x.${cat}` }, handler)).toBe(true);
      expect(canOpenMediaEntry({ kind: "file", category: cat, name: `x.${cat}` }, undefined)).toBe(false);
    }
    expect(canOpenMediaEntry({ kind: "file", category: "doc", name: "a.pdf" }, handler)).toBe(true);
    expect(canOpenMediaEntry({ kind: "file", category: "archive", name: "a.zip" }, handler)).toBe(false);
    expect(canOpenMediaEntry({ kind: "file", category: "other", name: "a.torrent" }, handler)).toBe(true);
    expect(canOpenMediaEntry({ kind: "folder", category: "video", name: "dir" }, handler)).toBe(false);
  });

  it("opens image, video, audio and unsupported files via double click, Enter, and context menu", async () => {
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
    expect(onOpenMedia).toHaveBeenNthCalledWith(4, { id: "doc-1", name: "拍摄清单.pdf", category: "doc" });
    doc.focus();
    await user.keyboard("{Enter}");
    expect(onOpenMedia).toHaveBeenNthCalledWith(5, { id: "doc-1", name: "拍摄清单.pdf", category: "doc" });
    fireEvent.contextMenu(doc, { clientX: 120, clientY: 120 });
    await user.click(await screen.findByRole("menuitem", { name: "打开" }));
    expect(onOpenMedia).toHaveBeenNthCalledWith(6, { id: "doc-1", name: "拍摄清单.pdf", category: "doc" });
  });

  it("keeps the archive dialog and opens the viewer card for a torrent (review UI-A, C2)", async () => {
    const originalWidth = window.innerWidth;
    window.innerWidth = 1440;
    onTestFinished(() => { window.innerWidth = originalWidth; });
    const user = userEvent.setup();
    const onOpenMedia = vi.fn();
    const onOpenArchive = vi.fn();
    const extraEntries: DriveEntry[] = [
      { id: "zip-1", name: "归档包.zip", kind: "file", category: "archive", sizeBytes: 10, modifiedAt: null, starred: false },
      { id: "tor-1", name: "种子.torrent", kind: "file", category: "other", sizeBytes: 10, modifiedAt: null, starred: false },
    ];
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: extraEntries, nextCursor: null })),
    };
    render(
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0}
        onSessionChanged={vi.fn()} onOpenMedia={onOpenMedia} onOpenArchive={onOpenArchive} />,
    );
    const zip = await screen.findByRole("option", { name: /归档包\.zip/ });
    await user.dblClick(zip);
    expect(onOpenArchive).toHaveBeenCalledWith({ id: "zip-1", name: "归档包.zip" });
    const torrent = screen.getByRole("option", { name: /种子\.torrent/ });
    expect(onOpenMedia).not.toHaveBeenCalled();
    await user.dblClick(torrent);
    torrent.focus();
    await user.keyboard("{Enter}");
    expect(onOpenMedia.mock.calls).toEqual(Array(2).fill([{ id: "tor-1", name: "种子.torrent", category: "other" }]));
    expect(onOpenArchive).toHaveBeenCalledOnce();
  });

  it("LC-58 an archive opens with the folder that holds it, and without one in the root", async () => {
    const user = userEvent.setup();
    const onOpenArchive = vi.fn();
    const zip = (id: string): DriveEntry => ({ id, name: `${id}.zip`, kind: "file", category: "archive", sizeBytes: 10, modifiedAt: null, starred: false });
    const folder: DriveEntry = { id: "folder-9", name: "旅行照片", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
    render(
      <FilesPage sessionId="s1" rootResetSignal={0} onSessionChanged={vi.fn()} onOpenArchive={onOpenArchive}
        drivePort={{ listDirectory: async ({ parentId }) => ({ items: parentId === null ? [folder, zip("root")] : [zip("inner")], nextCursor: null }) }} />,
    );
    await user.dblClick(await screen.findByRole("option", { name: /root\.zip/ }));
    expect(onOpenArchive).toHaveBeenLastCalledWith({ id: "root", name: "root.zip", folder: undefined });
    await user.dblClick(screen.getByRole("option", { name: /旅行照片/ }));
    await user.dblClick(await screen.findByRole("option", { name: /inner\.zip/ }));
    expect(onOpenArchive).toHaveBeenLastCalledWith({ id: "inner", name: "inner.zip", folder: { id: "folder-9", name: "旅行照片" } });
  });

  it("LC-55 opens nothing when onOpenMedia is absent", async () => {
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
    // LC-55: only an archive that the server can list opens the archive view.
    expect(onOpenArchive).not.toHaveBeenCalled();
  });

  it("LC-55 a .tar opens like any file without a preview, never the archive view", async () => {
    const user = userEvent.setup();
    const onOpenMedia = vi.fn();
    const onOpenArchive = vi.fn();
    const tar: DriveEntry = { id: "tar-1", name: "旅行照片.tar", kind: "file", category: "archive", sizeBytes: 10, modifiedAt: null, starred: false };
    render(
      <FilesPage sessionId="s1" drivePort={{ listDirectory: async () => ({ items: [tar], nextCursor: null }) }} rootResetSignal={0}
        onSessionChanged={vi.fn()} onOpenMedia={onOpenMedia} onOpenArchive={onOpenArchive} />,
    );
    await user.dblClick(await screen.findByRole("option", { name: /旅行照片\.tar/ }));
    expect(onOpenMedia).toHaveBeenCalledExactlyOnceWith({ id: "tar-1", name: "旅行照片.tar", category: "archive" });
    expect(onOpenArchive).not.toHaveBeenCalled();
  });
});
