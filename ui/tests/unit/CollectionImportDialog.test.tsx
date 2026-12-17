import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useEffect, useRef, useState } from "react";
import { describe, expect, it, vi } from "vitest";
import type { CollectionsPort } from "../../src/domain/collections";
import type { DriveEntry } from "../../src/domain/drive";
import { CollectionImportHost } from "../../src/features/collections/components/import/CollectionImportHost";
import { zhCN } from "../../src/locales/zh-CN";
import type { DriveListInput, DriveListOutput, ImportSearchInput, ImportSearchOutput } from "../../src/features/collections/components/import/useImportBrowser";

const entry = (id: string, name = id, kind: DriveEntry["kind"] = "file"): DriveEntry => ({
  id, name, kind, category: kind === "folder" ? "folder" : "video", sizeBytes: 1024, modifiedAt: null, starred: false,
});
const page = (...items: DriveEntry[]): DriveListOutput => ({ items, nextCursor: null });
const deferred = <T,>() => {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
};

function Harness({
  listDirectory, searchDrive, memberships = [], write, sessionId = "session-a", onImported = vi.fn(),
  membershipQuery = vi.fn(async () => memberships),
}: {
  listDirectory: (input: DriveListInput) => Promise<DriveListOutput>;
  searchDrive?: (input: ImportSearchInput) => Promise<ImportSearchOutput>;
  memberships?: { entryId: string; collectionIds: string[] }[];
  write?: CollectionsPort["setMemberships"];
  sessionId?: string;
  onImported?: (ids: string[]) => void;
  membershipQuery?: CollectionsPort["entryMemberships"];
}) {
  const [open, setOpen] = useState(false);
  const [feedback, setFeedback] = useState("");
  const [feedbackAction, setFeedbackAction] = useState<{ label: string; onClick: () => void } | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (trigger.current) trigger.current.getBoundingClientRect = () => ({ x: 0, y: 0, left: 0, top: 0, right: 100, bottom: 32, width: 100, height: 32, toJSON: () => ({}) });
  }, []);
  const port = {
    entryMemberships: membershipQuery,
    setMemberships: write ?? vi.fn(async () => null),
  } as Pick<CollectionsPort, "entryMemberships" | "setMemberships">;
  const publishFeedback = (message: string, _icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => { setFeedback(message); setFeedbackAction(action ?? null); };
  return <>
    <button ref={trigger} onClick={() => setOpen(true)}>导入…</button>
    <CollectionImportHost open={open} port={port} listDirectory={listDirectory} searchDrive={searchDrive} sessionId={sessionId} accountKey="account-a"
      collection={{ id: "collection-a", name: "电影" }} originElement={trigger.current}
      onClose={() => setOpen(false)} onImported={onImported} publishFeedback={publishFeedback} labels={zhCN.shell.import} />
    <output>{feedback}</output>{feedbackAction ? <button onClick={feedbackAction.onClick}>{feedbackAction.label}</button> : null}
  </>;
}

describe("CollectionImportDialog COL-4-R5/R9", () => {
  it("loads local rows before silent network replacement and checks each loaded page once", async () => {
    const network = deferred<DriveListOutput>();
    const memberships = deferred<{ entryId: string; collectionIds: string[] }[]>();
    const calls: (DriveListInput | undefined)[] = [];
    const membershipQuery = vi.fn().mockReturnValueOnce(memberships.promise).mockResolvedValue([]);
    const listDirectory = vi.fn((input: DriveListInput) => {
      calls.push(input);
      return input.localOnly ? Promise.resolve(page(entry("local", "本地文件"))) : network.promise;
    });
    render(<Harness listDirectory={listDirectory} membershipQuery={membershipQuery} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    expect(await screen.findByRole("option", { name: /本地文件/ })).toBeInTheDocument();
    expect(calls.map((call) => call?.localOnly)).toEqual([true, false]);
    expect(screen.queryByText("正在读取文件夹…")).not.toBeInTheDocument();
    expect(membershipQuery).toHaveBeenCalledTimes(1);
    expect(membershipQuery).toHaveBeenCalledWith({ expectedSessionId: "session-a", entryIds: ["local"] });
    expect(listDirectory.mock.calls[0]?.[0]).toMatchObject({ parentId: null, sortField: "name", sortDirection: "asc", foldersFirst: true });
    await waitFor(() => expect(screen.getByRole("option", { name: /本地文件/ })).toBeInTheDocument());
    await act(async () => network.resolve(page(entry("remote", "网络文件"))));
    expect(await screen.findByRole("option", { name: /网络文件/ })).toBeInTheDocument();
    expect(membershipQuery).toHaveBeenCalledTimes(2);
    expect(membershipQuery).toHaveBeenLastCalledWith({ expectedSessionId: "session-a", entryIds: ["remote"] });
    expect(screen.queryByRole("option", { name: /本地文件/ })).not.toBeInTheDocument();
  });

  it("shows collection members checked, disabled and labeled", async () => {
    const listDirectory = vi.fn(async () => page(entry("member", "已归档")));
    render(<Harness listDirectory={listDirectory} memberships={[{ entryId: "member", collectionIds: ["collection-a"] }]} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    const row = await screen.findByRole("option", { name: /已归档/ });
    expect(row).toHaveAttribute("aria-selected", "true");
    expect(row).toHaveAttribute("aria-disabled", "true");
    expect(within(row).getByText("已在合集中")).toBeVisible();
    const memberStatus = within(row).getByRole("button", { name: "已归档 已在合集中" });
    expect(memberStatus).toBeDisabled();
    expect(memberStatus).not.toHaveAttribute("aria-pressed");
  });

  it.each(["chevron", "Enter", "ArrowRight", "double-click"] as const)("allows drilling into a member folder by %s", async (method) => {
    const listDirectory = vi.fn(async (input: DriveListInput) => input.parentId === "member-folder"
      ? page(entry("inside", "目录内文件")) : page(entry("member-folder", "普通资料夹", "folder")));
    render(<Harness listDirectory={listDirectory} memberships={[{ entryId: "member-folder", collectionIds: ["collection-a"] }]} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    const folder = await screen.findByRole("option", { name: /普通资料夹/ });
    expect(folder).not.toHaveAttribute("aria-disabled", "true");
    if (method === "chevron") fireEvent.click(within(folder).getByRole("button", { name: "进入 普通资料夹" }));
    else if (method === "Enter" || method === "ArrowRight") fireEvent.keyDown(folder, { key: method });
    else fireEvent.doubleClick(folder);
    expect(await screen.findByRole("option", { name: /目录内文件/ })).toBeInTheDocument();
    expect(screen.getByLabelText("已选 0 项，来自 0 个文件夹")).toBeInTheDocument();
  });

  it("single row click selects instead of drilling (CONS-R14)", async () => {
    const listDirectory = vi.fn(async (input: DriveListInput) => input.parentId === "member-folder"
      ? page(entry("inside", "目录内文件")) : page(entry("member-folder", "普通资料夹", "folder")));
    render(<Harness listDirectory={listDirectory} memberships={[{ entryId: "member-folder", collectionIds: ["collection-a"] }]} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    const folder = await screen.findByRole("option", { name: /普通资料夹/ });
    fireEvent.click(folder);
    expect(screen.queryByRole("option", { name: /目录内文件/ })).not.toBeInTheDocument();
    expect(folder).toBeInTheDocument();
  });

  it("keeps cross-folder selections when returning to a breadcrumb", async () => {
    const listDirectory = vi.fn(async (input: DriveListInput) => input.parentId === "folder" ? page(entry("child", "子文件")) : page(entry("folder", "子目录", "folder"), entry("root", "根文件")));
    render(<Harness listDirectory={listDirectory} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    await screen.findByRole("option", { name: /子目录/ });
    // CONS-R14: a folder row enters on double-click, not a single click.
    fireEvent.doubleClick(await screen.findByRole("option", { name: /子目录/ }));
    fireEvent.click(await screen.findByRole("option", { name: /子文件/ }));
    fireEvent.click(screen.getByRole("button", { name: "全部文件" }));
    fireEvent.click(await screen.findByRole("option", { name: /根文件/ }));
    expect(screen.getByLabelText("已选 2 项，来自 2 个文件夹")).toBeInTheDocument();
    expect(screen.getByRole("option", { name: /根文件/ })).toHaveAttribute("aria-selected", "true");
  });

  it("adds a selected folder as one item and confirms with one membership call and event", async () => {
    const setMemberships = vi.fn<CollectionsPort["setMemberships"]>(async () => null);
    const onImported = vi.fn();
    const listDirectory = vi.fn(async () => page(entry("folder", "单项文件夹", "folder")));
    const changed = vi.fn(); window.addEventListener("mypikpak:collection-membership-changed", changed);
    render(<Harness listDirectory={listDirectory} write={setMemberships} onImported={onImported} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    const row = await screen.findByRole("option", { name: /单项文件夹/ });
    fireEvent.click(within(row).getByRole("button", { name: "选择 单项文件夹" }));
    fireEvent.click(screen.getByRole("button", { name: "导入 1 项" }));
    await waitFor(() => expect(setMemberships).toHaveBeenCalledTimes(1));
    expect(setMemberships).toHaveBeenCalledWith({ expectedSessionId: "session-a", entryIds: ["folder"], addCollectionIds: ["collection-a"], removeCollectionIds: [] });
    expect(changed).toHaveBeenCalledTimes(1);
    expect(onImported).toHaveBeenCalledWith(["folder"]);
    expect(await screen.findByText("已导入 1 项")).toBeInTheDocument();
    window.removeEventListener("mypikpak:collection-membership-changed", changed);
  });

  it("offers undo and removes the imported collection membership", async () => {
    const setMemberships = vi.fn<CollectionsPort["setMemberships"]>(async () => null);
    const listDirectory = vi.fn(async () => page(entry("file", "文件")));
    render(<Harness listDirectory={listDirectory} write={setMemberships} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    fireEvent.click(await screen.findByRole("option", { name: /文件/ }));
    fireEvent.click(screen.getByRole("button", { name: "导入 1 项" }));
    await screen.findByText("已导入 1 项");
    const undo = screen.getByRole("button", { name: "撤销" });
    fireEvent.click(undo);
    await waitFor(() => expect(setMemberships).toHaveBeenCalledTimes(2));
    expect(setMemberships.mock.calls[1]?.[0]).toEqual({ expectedSessionId: "session-a", entryIds: ["file"], addCollectionIds: [], removeCollectionIds: ["collection-a"] });
  });

  it("drops a selected id missing after the folder is revalidated", async () => {
    let rootReads = 0;
    const listDirectory = vi.fn(async (input: DriveListInput) => {
      if (input.parentId === "folder") return page(entry("child", "子文件"));
      rootReads++;
      return rootReads <= 2 ? page(entry("gone", "即将消失"), entry("folder", "子目录", "folder")) : page(entry("folder", "子目录", "folder"));
    });
    render(<Harness listDirectory={listDirectory} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    fireEvent.click(await screen.findByRole("option", { name: /即将消失/ }));
    fireEvent.doubleClick(await screen.findByRole("option", { name: /子目录/ }));
    fireEvent.click(await screen.findByRole("option", { name: /子文件/ }));
    fireEvent.click(screen.getByRole("button", { name: "全部文件" }));
    expect(await screen.findByText("1 项已不在原位置，已取消选择")).toBeInTheDocument();
    expect(screen.getByLabelText("已选 1 项，来自 1 个文件夹")).toBeInTheDocument();
  });

  it("supports arrow navigation, Space selection, Enter folder navigation, Alt+Left and Escape focus restore", async () => {
    const listDirectory = vi.fn(async (input: DriveListInput) => input.parentId === "folder" ? page(entry("child", "子文件")) : page(entry("folder", "子目录", "folder"), entry("file", "文件")));
    render(<Harness listDirectory={listDirectory} />);
    const trigger = screen.getByRole("button", { name: "导入…" });
    fireEvent.click(trigger);
    const folder = await screen.findByRole("option", { name: /子目录/ });
    act(() => folder.focus()); fireEvent.keyDown(folder, { key: "ArrowDown" }); fireEvent.keyDown(screen.getByRole("listbox"), { key: " " });
    expect(screen.getByLabelText("已选 1 项，来自 1 个文件夹")).toBeInTheDocument();
    act(() => folder.focus()); fireEvent.keyDown(folder, { key: "Enter" });
    expect(await screen.findByRole("option", { name: /子文件/ })).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("listbox"), { key: "ArrowLeft", altKey: true });
    expect(await screen.findByRole("option", { name: /子目录/ })).toBeInTheDocument();
    await act(async () => fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it("closes on session change without writing", async () => {
    const setMemberships = vi.fn(async () => null);
    const listDirectory = vi.fn(async () => page(entry("file", "文件")));
    const { rerender } = render(<Harness listDirectory={listDirectory} write={setMemberships} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    await screen.findByRole("option", { name: /文件/ });
    rerender(<Harness listDirectory={listDirectory} write={setMemberships} sessionId="session-b" />);
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(setMemberships).not.toHaveBeenCalled();
  });

  it("reports a deleted collection and closes", async () => {
    const setMemberships = vi.fn<CollectionsPort["setMemberships"]>(async () => { throw new Error("collections.invalid_input"); });
    const listDirectory = vi.fn(async () => page(entry("file", "文件")));
    render(<Harness listDirectory={listDirectory} write={setMemberships} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    fireEvent.click(await screen.findByRole("option", { name: /文件/ }));
    fireEvent.click(screen.getByRole("button", { name: "导入 1 项" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(await screen.findByText("合集已不存在")).toBeInTheDocument();
  });

  it("searches cloud drive inside import dialog and keeps selections across search and browse", async () => {
    const listDirectory = vi.fn(async () => page(entry("root-file", "根目录文件.mp4")));
    const searchDrive = vi.fn(async ({ keyword }: ImportSearchInput): Promise<ImportSearchOutput> => ({
      items: keyword === "海边"
        ? [{ ...entry("deep-1", "海边纪录片.mkv"), parentId: "folder-9", locationLabel: "旅行照片 / 2026" }]
        : [],
      nextCursor: null,
    }));
    render(<Harness listDirectory={listDirectory} searchDrive={searchDrive} />);
    fireEvent.click(screen.getByRole("button", { name: "导入…" }));
    await screen.findByRole("option", { name: /根目录文件\.mp4/ });

    const input = screen.getByRole("searchbox", { name: "搜索云盘文件或文件夹" });
    fireEvent.change(input, { target: { value: "海边" } });
    const hit = await screen.findByRole("option", { name: /海边纪录片\.mkv/ });
    expect(hit).toHaveTextContent("旅行照片 / 2026");
    fireEvent.click(hit);
    expect(screen.getByLabelText("已选 1 项，来自 1 个文件夹")).toBeInTheDocument();

    // Pressing Escape in non-empty search clears search without closing the dialog.
    fireEvent.keyDown(input, { key: "Escape" });
    expect(await screen.findByRole("option", { name: /根目录文件\.mp4/ })).toBeInTheDocument();
    expect(screen.getByLabelText("已选 1 项，来自 1 个文件夹")).toBeInTheDocument();
  });
});
