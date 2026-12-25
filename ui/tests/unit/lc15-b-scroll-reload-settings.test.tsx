// Review UI-A, B1, B2 and B6.
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import { FileList, type CollectionEntry, type FileListLabels } from "../../src/components";
import type { DriveEntry, DrivePort } from "../../src/features/files";
import { useDirectoryListing } from "../../src/features/files/hooks/useDirectoryListing";
import { SettingsModal, useSettings, type SettingsApplyStatus, type SettingsPort } from "../../src/features/settings";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";
import { deferred } from "./transfer-fixture";

describe("B1 a folder that grew past one page goes on behind its new first page", () => {
  const rows = (from: number, to: number): DriveEntry[] => Array.from({ length: to - from }, (_, index) => ({
    id: `f${from + index}`, name: `f${from + index}`, kind: "file", category: "image", sizeBytes: 1, modifiedAt: null, starred: false,
  }));

  it.each([[0], [40]])("%i rows before, 100 rows and a cursor after the reload", async (before) => {
    const second = deferred<Awaited<ReturnType<DrivePort["listDirectory"]>>>();
    const listDirectory = vi.fn<DrivePort["listDirectory"]>()
      .mockResolvedValueOnce({ items: rows(0, before), nextCursor: null })
      .mockResolvedValueOnce({ items: rows(0, 100), nextCursor: "server-2" })
      .mockReturnValueOnce(second.promise);
    const props = {
      drivePort: { listDirectory }, sessionId: `b1-${before}`, facet: null, pageRef: { current: null }, tailRef: { current: null },
      onSessionChanged: vi.fn(), canList: true, rootResetSignal: 0,
    };
    const { result, rerender } = renderHook(({ contentRevision }) => useDirectoryListing({ ...props, contentRevision }),
      { initialProps: { contentRevision: 0 } });
    await act(async () => {});
    expect(result.current.state.paginationStatus).toBe("exhausted");
    await act(async () => rerender({ contentRevision: 1 }));
    expect(result.current.state.items).toHaveLength(100);
    expect(result.current.state).toMatchObject({ paginationStatus: "loading_more", nextCursor: "server-2" });
    expect(listDirectory.mock.lastCall?.[0].cursor).toBe("server-2");
    await act(async () => second.resolve({ items: rows(100, 130), nextCursor: null }));
    expect(result.current.state.items).toHaveLength(130);
    expect(result.current.state.paginationStatus).toBe("exhausted");
  });
});

describe("B2 a scrolled list keeps one Tab stop", () => {
  const labels: FileListLabels = {
    collectionAriaLabel: "文件列表", colName: "名称", colSize: "大小", colModified: "修改时间", folderKindLabel: "文件夹", starredLabel: "已加星标",
  };
  const items = Array.from({ length: 600 }, (_, index): CollectionEntry => ({
    id: `item-${index}`, name: `项目 ${index}.mp4`, kind: "file", category: "video", sizeLabel: "12 MB", modifiedLabel: "2026-12-25", starred: false,
  }));

  it.each(["list", "grid"] as const)("%s: the first rendered entry takes it, an entry in view keeps it", async (viewMode) => {
    const scroll = document.body.appendChild(document.createElement("div"));
    scroll.className = "mp-content-scroll";
    onTestFinished(() => scroll.remove());
    Object.defineProperty(scroll, "clientHeight", { configurable: true, value: 600 });
    render(<FileList items={items} selectedIds={[]} viewMode={viewMode} labels={labels} onSelect={vi.fn()} onOpen={vi.fn()} />,
      { container: scroll });
    const stops = () => screen.getAllByRole("option").filter((option) => option.tabIndex === 0);
    expect(stops().map((option) => option.dataset.entryId)).toEqual(["item-0"]);
    scroll.scrollTop = 9_000;
    await act(async () => { fireEvent.scroll(scroll); await new Promise((resolve) => requestAnimationFrame(resolve)); });
    const rendered = screen.getAllByRole("option");
    expect(rendered[0]!.dataset.entryId).not.toBe("item-0");
    expect(stops()).toEqual([rendered[0]]);
    act(() => rendered[2]!.focus());
    expect(stops()).toEqual([rendered[2]]);
  });
});

describe("B6 an instant setting keeps its control enabled and focused while it is saved", () => {
  function Harness({ port }: { port: SettingsPort }) {
    const settings = useSettings({ port, sessionId: "s1", open: true });
    return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
  }
  async function open(section: string) {
    const saved = deferred<SettingsApplyStatus>();
    const base = createSyntheticSettingsPort("default");
    const update = vi.fn<SettingsPort["update"]>(() => saved.promise);
    const pickWallpaper = vi.fn<NonNullable<SettingsPort["pickWallpaper"]>>(base.pickWallpaper!);
    const pickDirectory = vi.fn<NonNullable<SettingsPort["pickDirectory"]>>(base.pickDirectory!);
    render(<Harness port={{ ...base, update, pickWallpaper, pickDirectory }} />);
    fireEvent.click(await screen.findByRole("button", { name: section }));
    const settle = () => act(async () => saved.resolve({ status: "storage_failed" }));
    return { update, pickWallpaper, pickDirectory, settle };
  }
  const choose = async (control: HTMLElement) => {
    control.focus();
    await act(async () => { fireEvent.click(control); });
    expect(control).toBeEnabled();
    expect(control).toHaveFocus();
  };

  it("the wallpaper tiles", async () => {
    const { update, pickWallpaper, settle } = await open("外观");
    const tiles = [...document.querySelectorAll<HTMLElement>(".mp-wallpaper-tile")];
    expect(tiles.length).toBeGreaterThan(3);
    await choose(tiles[1]!);
    expect(tiles[1]).toHaveAttribute("aria-pressed", "true");
    for (const tile of [tiles[0]!, tiles[2]!, tiles.at(-1)!]) await choose(tile);
    expect(update).toHaveBeenCalledOnce();
    expect(pickWallpaper).not.toHaveBeenCalled();
    await settle();
    await choose(tiles.at(-1)!);
    expect(pickWallpaper).toHaveBeenCalledOnce();
  });

  it("the speed limit and its button", async () => {
    const { update, settle } = await open("下载到 PC");
    const input = screen.getByRole("textbox", { name: "全局下载限速" });
    input.focus();
    fireEvent.change(input, { target: { value: "4096" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(input).toBeEnabled();
    expect(input).toHaveFocus();
    fireEvent.keyDown(input, { key: "Enter" });
    await choose(screen.getByRole("button", { name: "应用" }));
    expect(update).toHaveBeenCalledOnce();
    await settle();
  });

  it("O4 a speed limit confirmed during a save is applied after it, and a failure keeps the text typed since", async () => {
    const answers: ((status: SettingsApplyStatus) => void)[] = [];
    const { update } = await open("下载到 PC");
    update.mockImplementation(() => new Promise((resolve) => { answers.push(resolve); }));
    const input = screen.getByRole("textbox", { name: "全局下载限速" });
    const before = (input as HTMLInputElement).value;
    const enter = (value: string) => {
      fireEvent.change(input, { target: { value } });
      fireEvent.keyDown(input, { key: "Enter" });
    };
    const answer = (status: SettingsApplyStatus) => act(async () => answers.shift()!(status));
    const sent = () => update.mock.calls.map(([call]) => call.value);
    enter("2048");
    enter("4096");
    expect(update).toHaveBeenCalledOnce();
    // The first save fails: its value goes, the newer one is neither overwritten nor lost.
    await answer({ status: "storage_failed" });
    expect(input).toHaveValue("4096");
    expect(sent()).toEqual([expect.objectContaining({ value: 2048 }), expect.objectContaining({ value: 4096 })]);
    fireEvent.change(input, { target: { value: "81" } });
    await answer({ status: "storage_failed" });
    expect(input).toHaveValue("81");
    expect(update).toHaveBeenCalledTimes(2);
    // Untouched since the save, the field goes back to the limit that holds.
    enter("512");
    await answer({ status: "storage_failed" });
    expect(input).toHaveValue(before);
  });

  it("the button of the download folder", async () => {
    const { update, pickDirectory, settle } = await open("下载到 PC");
    const button = screen.getByRole("button", { name: "更改目录…" });
    await choose(button);
    expect(update).toHaveBeenCalledOnce();
    await choose(button);
    expect(pickDirectory).toHaveBeenCalledOnce();
    await settle();
  });
});
