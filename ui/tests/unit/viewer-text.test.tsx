// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  TEXT_LIKE_EXTENSIONS,
  TextReaderPage,
  isMonospaceTextFile,
  isTextLikeFileName,
  prettyPrintJson,
  type OpenedPlayback,
  type PlaybackPort,
} from "../../src/features/viewer";

afterEach(cleanup);

function makeOpened(name: string): OpenedPlayback {
  return {
    playbackId: "pb-txt-1",
    windowId: "viewer-1",
    generation: 1,
    entryId: "txt-1",
    name,
    state: "ready",
    film: {
      items: [{ entryId: "txt-1", name, category: "text" }],
      currentIndex: 0,
    },
  };
}

function makePort(readTextImpl: NonNullable<PlaybackPort["readText"]>): PlaybackPort {
  return {
    open: vi.fn(),
    control: vi.fn(),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(),
    readThumbnail: vi.fn(),
    readText: readTextImpl,
    release: vi.fn(),
  };
}

describe("Text reader extension table and JSON pretty-print (UI-R56.10)", () => {
  it("recognizes all UI-R56.10 text-like extensions and rejects non-text files", () => {
    const expected = [
      "txt", "md", "log", "json", "csv", "xml", "yaml", "yml", "ini", "srt", "ass", "vtt", "nfo",
      "js", "ts", "py", "rs", "go", "java", "c", "cpp", "h", "sh", "ps1", "bat", "html", "css",
    ];
    expect([...TEXT_LIKE_EXTENSIONS]).toEqual(expected);
    for (const ext of expected) {
      expect(isTextLikeFileName(`sample.${ext}`)).toBe(true);
      expect(isTextLikeFileName(`SAMPLE.${ext.toUpperCase()}`)).toBe(true);
    }
    expect(isTextLikeFileName("photo.jpg")).toBe(false);
    expect(isTextLikeFileName("doc.pdf")).toBe(false);
    expect(isTextLikeFileName("README")).toBe(false);

    expect(isMonospaceTextFile("app.log")).toBe(true);
    expect(isMonospaceTextFile("main.rs")).toBe(true);
    expect(isMonospaceTextFile("notes.txt")).toBe(false);
  });

  it("pretty-prints valid JSON and falls back cleanly on invalid JSON", () => {
    const valid = prettyPrintJson('{"a":1,"b":[2,3]}');
    expect(valid.formatted).toBe(true);
    expect(valid.text).toBe('{\n  "a": 1,\n  "b": [\n    2,\n    3\n  ]\n}');

    const invalidInput = "{not valid json";
    const invalid = prettyPrintJson(invalidInput);
    expect(invalid.formatted).toBe(false);
    expect(invalid.text).toBe(invalidInput);
  });

  it("renders text, wrap toggle, JSON pretty-print toggle, truncated notice, and window controls", async () => {
    const port = makePort(async () => ({
      text: '{"k":1}',
      truncated: true,
      encoding: "UTF-8",
    }));
    render(
      <TextReaderPage
        port={port}
        opened={makeOpened("config.json")}
        sessionId="s-1"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByText('{"k":1}')).toBeInTheDocument());
    expect(screen.getByText("仅显示前 2 MB")).toBeInTheDocument();
    expect(screen.getByText("UTF-8")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "最小化窗口" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "最大化或还原窗口" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "关闭窗口" })).toBeInTheDocument();

    const wrapBtn = screen.getByRole("button", { name: "自动换行" });
    expect(wrapBtn).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(wrapBtn);
    expect(wrapBtn).toHaveAttribute("aria-pressed", "false");

    const prettyBtn = screen.getByRole("button", { name: "格式化 JSON" });
    expect(prettyBtn).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(prettyBtn);
    expect(prettyBtn).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText((content) => content.includes('"k": 1'))).toBeInTheDocument();
  });

  it("renders large text in content-visibility: auto chunks", async () => {
    const lines = Array.from({ length: 450 }, (_, idx) => `line-${idx}`).join("\n");
    const port = makePort(async () => ({
      text: lines,
      truncated: false,
      encoding: "UTF-8",
    }));
    const { container } = render(
      <TextReaderPage
        port={port}
        opened={makeOpened("large.log")}
        sessionId="s-1"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByText("UTF-8")).toBeInTheDocument());
    const chunks = container.querySelectorAll("pre.mp-text-reader-chunk");
    expect(chunks.length).toBe(3);
  });
});
