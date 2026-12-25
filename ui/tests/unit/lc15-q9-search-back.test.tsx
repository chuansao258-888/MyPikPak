// Review ui7, Q9: KBD-4 on 搜索结果. Leaving it runs the function behind × of the search field.
import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { expect, it, vi } from "vitest";
import { SearchShell } from "../../src/features/search";
import { hitsPort } from "./search-helpers";

const searchPort = hitsPort();

function Shell({ onClearSearch }: { onClearSearch: () => void }) {
  const [page, setPage] = useState("files");
  return <div className="mp-main-col">
    <div id="mp-search-toolbar-slot" />
    <SearchShell activePage={page} sessionId="s1" searchPort={searchPort} drivePort={{ listDirectory: vi.fn() } as never} canDownload={false}
      onNavigate={setPage} onClearSearch={() => { onClearSearch(); setPage("files"); }} onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} />
  </div>;
}

function ToggleShell() {
  const [page, setPage] = useState("files");
  return <div className="mp-main-col">
    <div id="mp-search-toolbar-slot" />
    <button type="button" onClick={() => setPage("files")}>go-files</button>
    <button type="button" onClick={() => setPage("search")}>go-search</button>
    <SearchShell activePage={page} sessionId="s1" searchPort={searchPort} drivePort={{ listDirectory: vi.fn() } as never} canDownload={false}
      onNavigate={setPage} onClearSearch={() => setPage("files")} onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} />
  </div>;
}

it("F7 the hidden search results page is inert and active again on return", async () => {
  render(<ToggleShell />);
  const field = screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  fireEvent.change(field, { target: { value: "海边" } });
  await act(async () => { fireEvent.keyDown(field, { key: "Enter" }); });
  const keepalive = document.querySelector<HTMLElement>(".mp-search-keepalive")!;
  expect(keepalive).toBeVisible();
  expect(keepalive).not.toHaveAttribute("inert");
  expect(keepalive).not.toHaveAttribute("aria-hidden");
  fireEvent.click(screen.getByRole("button", { name: "go-files" }));
  expect(keepalive).not.toBeVisible();
  expect(keepalive).toHaveAttribute("inert");
  expect(keepalive).toHaveAttribute("aria-hidden", "true");
  fireEvent.click(screen.getByRole("button", { name: "go-search" }));
  expect(keepalive).toBeVisible();
  expect(keepalive).not.toHaveAttribute("inert");
  expect(keepalive).not.toHaveAttribute("aria-hidden");
});

it.each([{ key: "Backspace" }, { key: "ArrowLeft", altKey: true }])("Q9 %j leaves the results and empties the search", async (init) => {
  const onClearSearch = vi.fn();
  render(<Shell onClearSearch={onClearSearch} />);
  const field = screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  fireEvent.change(field, { target: { value: "海边" } });
  await act(async () => { fireEvent.keyDown(field, { key: "Enter" }); });
  expect(screen.getByRole("option", { name: /海边日记\.mp4/ })).toBeInTheDocument();
  // In the field the key edits the text.
  fireEvent.keyDown(field, init);
  expect(onClearSearch).not.toHaveBeenCalled();
  expect(fireEvent.keyDown(document.body, init)).toBe(false);
  expect(onClearSearch).toHaveBeenCalledOnce();
  expect(screen.queryByRole("option", { name: /海边日记\.mp4/ })).toBeNull();
  expect(field).toHaveValue("");
});
