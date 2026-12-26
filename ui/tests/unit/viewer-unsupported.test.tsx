// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ViewerPage,
  type OpenedPlayback,
  type PlaybackPort,
} from "../../src/features/viewer";

afterEach(cleanup);

function createUnsupportedPort(overrides: Partial<PlaybackPort> = {}) {
  const hostActions: string[] = [];
  let currentIndex = 0;
  let generation = 1;
  const items = [
    { entryId: "raw-1", name: "设计稿.psd", category: "image" as const, sizeBytes: 52_428_800 },
    { entryId: "img-1", name: "风景照片_1.jpg", category: "image" as const, sizeBytes: 1_200_000 },
  ];
  const makeOpened = (): OpenedPlayback => ({
    playbackId: "pb-1",
    windowId: "viewer",
    generation,
    entryId: items[currentIndex]!.entryId,
    name: items[currentIndex]!.name,
    state: "ready",
    film: { items, currentIndex },
  });
  const port: PlaybackPort = {
    open: vi.fn(async () => makeOpened()),
    control: vi.fn(async (input) => {
      if (input.action === "step_next" && currentIndex < items.length - 1) {
        currentIndex += 1;
        generation += 1;
      } else if (input.action === "step_prev" && currentIndex > 0) {
        currentIndex -= 1;
        generation += 1;
      }
      return makeOpened();
    }),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async ({ action }) => {
      hostActions.push(action);
      return { accepted: true, route: "workspace" as const };
    }),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => {
      if (items[currentIndex]!.entryId === "raw-1") {
        throw { code: "preview_unsupported", messageKey: "playback.preview_unsupported", retry: "none" };
      }
      return { blobUrl: "blob:img-ok", width: 4032, height: 3024 };
    }),
    readThumbnail: vi.fn(async () => {
      throw { code: "source_unreadable", retry: "none" };
    }),
    release: vi.fn(),
    ...overrides,
  };
  return { port, hostActions };
}

describe("ViewerPage unsupported preview state (R58-D)", () => {
  it("shows the unsupported card with name, size and 下载 instead of the generic read failure", async () => {
    const { port } = createUnsupportedPort();
    render(<ViewerPage port={port} entryId="raw-1" sessionId="s-1" />);

    await waitFor(() => expect(screen.getByText("此格式暂不支持预览")).toBeInTheDocument());
    const card = within(screen.getByRole("alert"));
    expect(card.getByText(/设计稿\.psd/)).toBeInTheDocument();
    expect(card.getByText(/50\.0 MB/)).toBeInTheDocument();
    expect(card.getByRole("button", { name: /^下载$/ })).toBeInTheDocument();
    expect(card.queryByRole("button", { name: "用默认应用打开" })).not.toBeInTheDocument();
    expect(screen.queryByText("预览读取失败")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "重新读取图片" })).not.toBeInTheDocument();
  });

  it("routes 下载 to the download host action and omits 用默认应用打开", async () => {
    const { port, hostActions } = createUnsupportedPort();
    render(<ViewerPage port={port} entryId="raw-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("此格式暂不支持预览")).toBeInTheDocument());
    const card = within(screen.getByRole("alert"));

    fireEvent.click(screen.getByRole("button", { name: /^下载$/ }));
    await waitFor(() => expect(hostActions).toContain("download"));
    expect(card.queryByRole("button", { name: "用默认应用打开" })).not.toBeInTheDocument();
    expect(card.getByText("服务器没有该格式的预览，可以下载原文件。", { exact: true })).toBeInTheDocument();
    expect(port.requestHostAction).toHaveBeenCalledWith(
      expect.objectContaining({ action: "download", expectedSessionId: "s-1" }),
    );
  });

  it("keeps the generic failure card for transient read errors", async () => {
    const { port } = createUnsupportedPort({
      readImage: vi.fn(async () => {
        throw { code: "network_failed", retry: "manual" };
      }),
    });
    render(<ViewerPage port={port} entryId="raw-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("预览读取失败")).toBeInTheDocument());
    expect(screen.queryByText("此格式暂不支持预览")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "重新读取图片" })).toBeInTheDocument();
  });

  it("stepping to a supported image leaves the unsupported state and renders the image", async () => {
    const { port } = createUnsupportedPort();
    render(<ViewerPage port={port} entryId="raw-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("此格式暂不支持预览")).toBeInTheDocument());

    // R58-E: the toolbar ‹ › buttons were replaced by the stage edge 上一张/下一张 buttons.
    fireEvent.click(screen.getByRole("button", { name: "下一张" }));
    await waitFor(() => expect(screen.queryByText("此格式暂不支持预览")).not.toBeInTheDocument());
    await waitFor(() => expect(screen.getByAltText("风景照片_1.jpg")).toBeInTheDocument());
  });

  it("shows the unknown-size label when the film item has no size", async () => {
    const { port } = createUnsupportedPort();
    const open = port.open!;
    port.open = vi.fn(async (input) => {
      const opened = await open(input);
      return {
        ...opened,
        film: {
          ...opened.film,
          items: opened.film.items.map((item) => ({ ...item, sizeBytes: null })),
        },
      };
    });
    render(<ViewerPage port={port} entryId="raw-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText(/大小未知/)).toBeInTheDocument());
  });
});

describe("LC-57 LC-55 a file without a preview", () => {
  const openFile = (name: string) => createUnsupportedPort({
    open: vi.fn(async (): Promise<OpenedPlayback> => ({
      playbackId: "pb-1", windowId: "viewer", generation: 1, entryId: "file-1", name, state: "ready",
      film: { items: [{ entryId: "file-1", name, category: "noPreview", sizeBytes: 4096 }], currentIndex: 0 },
    })),
  });

  it("LC-57 shows the card without one image or thumbnail request", async () => {
    const { port } = openFile("拍摄清单.pdf");
    render(<ViewerPage port={port} entryId="file-1" sessionId="s-1" />);
    await waitFor(() => expect(screen.getByText("此格式暂不支持预览")).toBeInTheDocument());
    const card = within(screen.getByRole("alert"));
    expect(card.getByRole("button", { name: /^下载$/ })).toBeInTheDocument();
    expect(card.queryByRole("button", { name: "用默认应用打开" })).not.toBeInTheDocument();
    expect(card.queryByRole("button", { name: "解包为文件夹" })).toBeNull();
    expect(port.readImage).not.toHaveBeenCalled();
    expect(port.readThumbnail).not.toHaveBeenCalled();
  });

  it("LC-55 the card of a .tar unpacks it in the workspace and closes the window", async () => {
    const { port, hostActions } = openFile("旅行照片.tar");
    render(<ViewerPage port={port} entryId="file-1" sessionId="s-1" />);
    fireEvent.click(await screen.findByRole("button", { name: "解包为文件夹" }));
    await waitFor(() => expect(port.close).toHaveBeenCalled());
    expect(hostActions).toEqual(["unpackTar"]);
  });
});
