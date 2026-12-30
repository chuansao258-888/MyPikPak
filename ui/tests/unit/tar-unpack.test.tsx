import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { FeedbackProvider } from "../../src/components/feedback";
import { FeedbackToastHost } from "../../src/components/Toast";
import type { TarPackResult, TarTaskSnapshot } from "../../src/domain/cloud";
import { FilesPage, type DriveEntry, type DrivePort, type FilesPageProps } from "../../src/features/files";

const row = (id: string, name: string, kind: DriveEntry["kind"] = "file"): DriveEntry =>
  ({ id, name, kind, category: kind === "folder" ? "folder" : "archive", sizeBytes: kind === "folder" ? null : 64, modifiedAt: null, starred: false });
const rows = [row("a", "旅行照片.tar"), row("b", "工作资料.TAR"), row("zip", "配乐参考.zip"), row("dir", "备份.tar", "folder")];
const drivePort: DrivePort = { listDirectory: async () => ({ items: rows, nextCursor: null }), setStarred: vi.fn() };
const run = (result: Partial<TarPackResult>): TarPackResult =>
  ({ operationId: "u-1", state: "confirmed", replayed: false, errorCode: null, convertedIds: [], stoppedId: null, ...result });

const page = (props: Partial<FilesPageProps>) => (
  <FilesPage sessionId="s" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} {...props} />);
const option = (name: string) => screen.getByRole("option", { name: new RegExp(name) });
const barAction = () => within(document.querySelector<HTMLElement>(".mp-selection-bar")!).queryByRole("button", { name: "解包为文件夹" });
const notice = () => document.querySelector<HTMLElement>(".mp-batch-result");

async function select(...names: string[]) {
  await screen.findAllByRole("option");
  names.forEach((name, index) => fireEvent.click(option(name), { ctrlKey: index > 0 }));
}

describe("LC-56 解包为文件夹", () => {
  it("LC-56 is offered in the bar and the menu only when every selected item is a .tar file", async () => {
    render(page({ unpackTar: vi.fn() }));
    const offered = async (...names: string[]) => {
      await select(...names);
      const bar = barAction() !== null;
      fireEvent.contextMenu(option(names[0]!), { clientX: 20, clientY: 20 });
      const menu = await screen.findByRole("menu", { name: "条目操作" });
      const inMenu = within(menu).queryByRole("menuitem", { name: "解包为文件夹" }) !== null;
      fireEvent.keyDown(menu, { key: "Escape" });
      return [bar, inMenu];
    };
    expect(await offered("旅行照片")).toEqual([true, true]);
    expect(await offered("旅行照片", "工作资料")).toEqual([true, true]);
    expect(await offered("旅行照片", "配乐参考")).toEqual([false, false]);
    expect(await offered("备份")).toEqual([false, false]);
  });

  it("LC-56 the rows are folders before the server answers, and one request carries every id", async () => {
    let answer!: (result: TarPackResult) => void;
    const unpackTar = vi.fn(() => new Promise<TarPackResult>((resolve) => { answer = resolve; }));
    render(<FeedbackProvider>{page({ unpackTar })}</FeedbackProvider>);
    await select("旅行照片", "工作资料");
    const action = barAction()!;
    fireEvent.click(action);
    fireEvent.click(action);
    expect(screen.queryByRole("option", { name: /旅行照片\.tar/ })).toBeNull();
    expect(option("旅行照片")).toHaveAttribute("aria-selected", "true");
    expect(option("工作资料")).not.toHaveTextContent(".TAR");
    expect(unpackTar).toHaveBeenCalledExactlyOnceWith(
      { entryIds: ["a", "b"], originFolderId: null, expectedSessionId: "s", requestId: expect.any(String) });
    await act(async () => { answer(run({ convertedIds: ["a", "b"] })); });
    expect(option("旅行照片")).not.toHaveTextContent(".tar");
    expect(screen.getByText("已解包 2 项")).toBeVisible();
    expect(screen.queryByRole("button", { name: "查看" })).toBeNull();
    expect(notice()).toBeNull();
  });

  it("LC-61 the rows say 解包中… until the answer and are not unpacked again meanwhile", async () => {
    let answer!: (result: TarPackResult) => void;
    const unpackTar = vi.fn(() => new Promise<TarPackResult>((resolve) => { answer = resolve; }));
    const createTarPack = vi.fn();
    const view = render(page({ unpackTar, createTarPack }));
    const pending = () => screen.getAllByRole("option").filter((item) => item.dataset.pending === "true" && item.textContent!.includes("解包中…"));
    await select("旅行照片", "工作资料");
    fireEvent.click(barAction()!);
    expect(pending()).toHaveLength(2);
    // The rows already look like folders, but neither way is offered while the server works.
    expect(barAction()).toBeNull();
    expect(screen.queryByRole("button", { name: "打包为 tar" })).toBeNull();
    view.rerender(page({ unpackTar, createTarPack, hostActionRequest: { token: 1, action: "unpackTar", entry: row("a", "旅行照片.tar") } }));
    expect(unpackTar).toHaveBeenCalledOnce();
    await act(async () => { answer(run({ convertedIds: ["a", "b"] })); });
    expect(pending()).toHaveLength(0);
    expect(screen.getByRole("button", { name: "打包为 tar" })).toBeVisible();
  });

  it("A2 an unknown outcome restores the archive, refreshes, and can be checked again", async () => {
    const listDirectory = vi.fn().mockResolvedValue({ items: rows, nextCursor: null });
    const getTarStatus = vi.fn().mockResolvedValue({ operationId: "u-1", state: "failed", errorCode: "tar_unpack_refused" });
    render(page({ drivePort: { listDirectory }, getTarStatus,
      unpackTar: vi.fn().mockResolvedValue(run({ state: "outcome_unknown", stoppedId: "a" })) }));
    await select("旅行照片");
    fireEvent.click(barAction()!);
    expect(option("旅行照片")).toHaveTextContent("解包中…");
    await waitFor(() => expect(notice()).toHaveTextContent("结果未知 1 项"));
    expect(option("旅行照片")).not.toHaveTextContent("解包中…");
    expect(option("旅行照片\\.tar")).toBeVisible();
    expect(listDirectory).toHaveBeenCalledTimes(2);
    fireEvent.click(within(notice()!).getByRole("button", { name: "重新核对" }));
    await waitFor(() => expect(notice()).toHaveTextContent("失败 1 项"));
    expect(option("旅行照片\\.tar")).toBeVisible();
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(3));
  });

  it("A13 a late reconcile answer cannot replace a newer batch card", async () => {
    const unpackTar = vi.fn()
      .mockResolvedValueOnce(run({ state: "outcome_unknown", stoppedId: "a" }))
      .mockResolvedValueOnce(run({ operationId: "u-2", state: "failed", stoppedId: "b" }));
    let answer!: (status: TarTaskSnapshot) => void;
    const getTarStatus = vi.fn(() => new Promise<TarTaskSnapshot>((resolve) => { answer = resolve; }));
    render(page({ unpackTar, getTarStatus }));
    await select("旅行照片");
    fireEvent.click(barAction()!);
    fireEvent.click(await screen.findByRole("button", { name: "重新核对" }));
    await select("工作资料");
    fireEvent.click(barAction()!);
    await waitFor(() => expect(notice()).toHaveTextContent("失败 1 项工作资料.TAR"));
    await act(async () => { answer({ operationId: "u-1", state: "confirmed", fileName: null, originLabel: null, errorCode: null }); });
    expect(notice()).toHaveTextContent("失败 1 项工作资料.TAR");
  });

  it("R17-F4 a new batch card works during the old exit and dismisses the toast", async () => {
    const unpackTar = vi.fn()
      .mockResolvedValueOnce(run({ state: "failed", stoppedId: "a" }))
      .mockResolvedValueOnce(run({ operationId: "u-2", state: "outcome_unknown", stoppedId: "b" }));
    const getTarStatus = vi.fn(() => new Promise<TarTaskSnapshot>(() => undefined));
    function Harness() {
      const [showToast, setShowToast] = useState(false);
      return <>
        {page({ unpackTar, getTarStatus })}
        <button type="button" onClick={() => setShowToast(true)}>Show toast</button>
        <FeedbackToastHost item={showToast ? { key: 1, message: "打包完成" } : null}
          onDone={() => setShowToast(false)} />
      </>;
    }
    render(<Harness />);
    await select("旅行照片");
    fireEvent.click(barAction()!);
    await waitFor(() => expect(notice()).toHaveTextContent("失败 1 项旅行照片.tar"));
    const oldCard = notice()!;
    let finishExit!: () => void;
    const finished = new Promise<void>((resolve) => { finishExit = resolve; });
    const animate = vi.fn(() => ({ finished, cancel: vi.fn() }));
    Object.defineProperty(oldCard, "animate", { value: animate });
    fireEvent.click(within(oldCard).getByRole("button", { name: "关闭" }));
    expect(animate).toHaveBeenCalledOnce();
    fireEvent.click(screen.getByRole("button", { name: "Show toast" }));
    expect(screen.getByText("打包完成")).toBeVisible();

    await select("工作资料");
    fireEvent.click(barAction()!);
    await waitFor(() => expect(notice()).toHaveTextContent("结果未知 1 项工作资料.TAR"));
    const newCard = notice()!;
    expect(newCard).not.toBe(oldCard);
    expect(oldCard).not.toBeInTheDocument();
    expect(newCard).toBeVisible();
    expect(screen.queryByText("打包完成")).toBeNull();
    fireEvent.click(within(newCard).getByRole("button", { name: "重新核对" }));
    expect(getTarStatus).toHaveBeenCalledExactlyOnceWith({ operationId: "u-2", expectedSessionId: "s" });
    let finishNewExit!: () => void;
    const newExit = new Promise<void>((resolve) => { finishNewExit = resolve; });
    const animateNewCard = vi.fn(() => ({ finished: newExit, cancel: vi.fn() }));
    Object.defineProperty(newCard, "animate", { value: animateNewCard });
    fireEvent.click(within(newCard).getByRole("button", { name: "关闭" }));
    expect(animateNewCard).toHaveBeenCalledOnce();
    await act(async () => { finishExit(); });
    expect(newCard).toBeVisible();
    await act(async () => { finishNewExit(); });
    expect(notice()).toBeNull();
  });

  it("A4 a nonterminal unpack reply counts as unknown", async () => {
    const getTarStatus = vi.fn();
    render(<FeedbackProvider>{page({ getTarStatus, unpackTar: vi.fn().mockResolvedValue(run({ state: "running" })) })}</FeedbackProvider>);
    await select("旅行照片");
    fireEvent.click(barAction()!);
    expect(await screen.findByRole("button", { name: "重新核对" })).toBeEnabled();
    expect(notice()).toHaveTextContent("结果未知 1 项");
    expect(screen.queryByText("已解包 0 项")).toBeNull();
  });

  it("R17-F3 A15 an unpacking folder only opens once the server answers", async () => {
    let answer!: (result: TarPackResult) => void;
    const unpackTar = vi.fn(() => new Promise<TarPackResult>((resolve) => { answer = resolve; }));
    const listDirectory = vi.fn().mockResolvedValue({ items: rows, nextCursor: null });
    render(page({ drivePort: { listDirectory }, unpackTar }));
    await select("旅行照片");
    fireEvent.click(barAction()!);
    fireEvent.doubleClick(option("旅行照片"));
    expect(listDirectory).toHaveBeenCalledOnce();
    fireEvent.contextMenu(option("旅行照片"), { clientX: 20, clientY: 20 });
    const menu = screen.getByRole("menu", { name: "条目操作" });
    expect(within(menu).queryByRole("menuitem", { name: "打开" })).toBeNull();
    fireEvent.keyDown(menu, { key: "Escape" });
    await act(async () => { answer(run({ convertedIds: ["a"] })); });
    fireEvent.contextMenu(option("旅行照片"), { clientX: 20, clientY: 20 });
    const settledMenu = screen.getByRole("menu", { name: "条目操作" });
    expect(within(settledMenu).getByRole("menuitem", { name: "打开" })).toBeVisible();
    fireEvent.keyDown(settledMenu, { key: "Escape" });
    await act(async () => { fireEvent.doubleClick(option("旅行照片")); });
    expect(listDirectory).toHaveBeenLastCalledWith(expect.objectContaining({ parentId: "a" }));
  });

  it("LC-56 LC-54 a refused archive rolls back with everything after it, and the notice names it with the reason", async () => {
    const unpackTar = vi.fn().mockResolvedValue(run({ state: "failed", errorCode: "tar_unpack_refused", stoppedId: "a" }));
    render(page({ unpackTar }));
    await select("旅行照片", "工作资料");
    fireEvent.click(barAction()!);
    await waitFor(() => expect(notice()).not.toBeNull());
    expect(notice()).toHaveTextContent("失败 1 项旅行照片.tar只能解包由「打包为 tar」生成的文件跳过 1 项工作资料.TAR");
    expect(within(notice()!).queryByRole("button", { name: "仅重试失败项" })).toBeNull();
    expect(option("旅行照片\\.tar")).toBeInTheDocument();
    expect(option("工作资料\\.TAR")).toBeInTheDocument();
    fireEvent.click(within(notice()!).getByRole("button", { name: "关闭" }));
    await waitFor(() => expect(notice()).toBeNull());
  });

  it("LC-56 the viewer card can unpack a file of another folder: the host finds its parent, the list stays as it is", async () => {
    const unpackTar = vi.fn().mockResolvedValue(run({ state: "failed", errorCode: "tar_unpack_failed", stoppedId: "far" }));
    const view = render(page({ unpackTar }));
    await screen.findAllByRole("option");
    view.rerender(page({ unpackTar, hostActionRequest: { token: 1, action: "unpackTar", entry: row("far", "远处.tar") } }));
    await waitFor(() => expect(notice()).toHaveTextContent("远处.tar解包失败，请稍后重试"));
    expect(unpackTar).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ entryIds: ["far"], originFolderId: null }));
    expect(screen.getAllByRole("option")).toHaveLength(rows.length);
  });
});

it("LC-54 an empty folder stops a pack: the notice names it with the server's reason", async () => {
  const folders = [row("one", "旅行照片", "folder"), row("two", "空归档夹", "folder")];
  const createTarPack = vi.fn().mockResolvedValue(
    run({ state: "failed", errorCode: "tar_folder_empty", convertedIds: ["one"], stoppedId: "two" }));
  render(page({ createTarPack, tarNameManagedByServer: true, drivePort: { listDirectory: async () => ({ items: folders, nextCursor: null }) } }));
  await select("旅行照片", "空归档夹");
  fireEvent.click(screen.getByRole("button", { name: "打包为 tar" }));
  fireEvent.click(within(screen.getByRole("dialog", { name: "打包为 tar" })).getByRole("button", { name: "打包" }));
  await waitFor(() => expect(notice()).not.toBeNull());
  expect(notice()).toHaveTextContent("成功 1 项旅行照片失败 1 项空归档夹空文件夹不能打包");
  expect(within(notice()!).queryByRole("button", { name: "仅重试失败项" })).toBeNull();
  expect(within(notice()!).getByRole("button", { name: "关闭" })).toBeVisible();
});
