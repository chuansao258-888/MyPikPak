import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FilesPage, type DriveEntry, type DriveEntryDetail, type DrivePort } from "../../src/features/files";
import type { NamesTakenLookup, NamesTakenResult } from "../../src/domain/namesTaken";

const folder: DriveEntry = {
  id: "travel", name: "旅行", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false,
};
const doc: DriveEntry = {
  id: "doc", name: "说明", kind: "file", category: "doc", sizeBytes: 10, modifiedAt: null, starred: false,
};
const clip: DriveEntry = {
  id: "clip", name: "视频", kind: "file", category: "video", sizeBytes: 20, modifiedAt: null, starred: false,
};

function detail(entry: DriveEntry, folderId: string | null = null, name = entry.name): DriveEntryDetail {
  return {
    ...entry,
    name,
    locationPath: folderId
      ? [{ id: null, name: "全部文件" }, { id: folderId, name: "其他文件夹" }]
      : [{ id: null, name: "全部文件" }],
    createdAt: null,
    folderStats: null,
  };
}

function taken(takenBy: string, suggestedName: string): NamesTakenResult {
  return { parentId: null, items: [{ taken: true, takenBy, suggestedName }] };
}

function notTaken(suggestedName: string): NamesTakenResult {
  return { parentId: null, items: [{ taken: false, takenBy: null, suggestedName }] };
}

function renderFiles(options: {
  namesTaken?: NamesTakenLookup;
  createFolder?: NonNullable<DrivePort["createFolder"]>;
  renameEntry?: NonNullable<DrivePort["renameEntry"]>;
  getEntry?: NonNullable<DrivePort["getEntry"]>;
  onPublishFeedback?: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
  onSessionChanged?: (error: import("../../src/features/files").DrivePortError, expectedSessionId: string) => void;
} = {}) {
  const toolbar = document.createElement("div");
  document.body.append(toolbar);
  const createFolder = options.createFolder ?? vi.fn<NonNullable<DrivePort["createFolder"]>>(async ({ name }) => ({
    status: "created", entry: { ...folder, id: "created", name },
  }));
  const renameEntry = options.renameEntry ?? vi.fn<NonNullable<DrivePort["renameEntry"]>>(async ({ entryId, newName }) => ({
    status: "renamed", entry: { ...folder, id: entryId, name: newName },
  }));
  const drivePort: DrivePort = {
    listDirectory: async () => ({ items: [folder, doc, clip], nextCursor: null }),
    createFolder,
    renameEntry,
    ...(options.getEntry ? { getEntry: options.getEntry } : {}),
  };
  const view = render(
    <FilesPage
      sessionId="s"
      drivePort={drivePort}
      rootResetSignal={0}
      onSessionChanged={options.onSessionChanged ?? vi.fn()}
      onPublishFeedback={options.onPublishFeedback}
      toolbarActionsHost={toolbar}
      namesTaken={options.namesTaken}
    />,
  );
  return { view, toolbar, createFolder, renameEntry };
}

async function openCreate(toolbar: HTMLElement) {
  await screen.findByRole("option", { name: /旅行/ });
  fireEvent.click(within(toolbar).getByRole("button", { name: "新建文件夹" }));
  const dialog = within(screen.getByRole("dialog", { name: "新建文件夹" }));
  return {
    dialog,
    input: dialog.getByRole("textbox"),
    submit: dialog.getByRole("button", { name: "创建" }),
  };
}

async function openRename(entryName: RegExp) {
  const row = await screen.findByRole("option", { name: entryName });
  fireEvent.contextMenu(row);
  fireEvent.click(await screen.findByRole("menuitem", { name: "重命名" }));
  const dialog = within(screen.getByRole("dialog", { name: "重命名" }));
  return {
    dialog,
    input: dialog.getByRole("textbox"),
    submit: dialog.getByRole("button", { name: "重命名" }),
  };
}

describe("NAM-3 / NAM-4 name check inline hint", () => {
  it("shows the hint while typing, disables submit, and Enter respects the disabled state", async () => {
    const namesTaken = vi.fn<NamesTakenLookup>(async (input) => {
      const name = input.items[0]!.name;
      return name === "旅行" ? taken("travel", "旅行(1)") : notTaken(`${name}(1)`);
    });
    const getEntry = vi.fn<NonNullable<DrivePort["getEntry"]>>(async () => detail(folder));
    const { toolbar, createFolder } = renderFiles({ namesTaken, getEntry });
    const { dialog, input, submit } = await openCreate(toolbar);

    fireEvent.change(input, { target: { value: "旅行" } });
    expect(await screen.findByText("此文件夹中已有同名文件夹。")).toBeVisible();
    expect(dialog.getByRole("button", { name: "改用建议名称：旅行(1)" })).toBeVisible();
    expect(submit).toBeDisabled();
    expect(namesTaken).toHaveBeenCalledWith({
      expectedSessionId: "s", parentId: null, renameEntryId: null, items: [{ name: "旅行", kind: "folder" }],
    });
    await waitFor(() => expect(getEntry).toHaveBeenCalledTimes(1));
    expect(getEntry).toHaveBeenCalledWith({ entryId: "travel", expectedSessionId: "s" });

    fireEvent.keyDown(input, { key: "Enter" });
    expect(createFolder).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "新建文件夹" })).toBeVisible();

    fireEvent.click(dialog.getByRole("button", { name: "改用建议名称：旅行(1)" }));
    expect(input).toHaveValue("旅行(1)");
    await waitFor(() => expect(submit).not.toBeDisabled());
    expect(screen.queryByText("此文件夹中已有同名文件夹。")).toBeNull();
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(createFolder).toHaveBeenCalledWith(expect.objectContaining({
      expectedSessionId: "s", parentId: null, name: "旅行(1)",
    })));
  });

  it("drops a late answer for an earlier draft", async () => {
    const pending: { name: string; resolve: (result: NamesTakenResult) => void }[] = [];
    const namesTaken = vi.fn<NamesTakenLookup>((input) => new Promise<NamesTakenResult>((resolve) => {
      pending.push({ name: input.items[0]!.name, resolve });
    }));
    const getEntry = vi.fn<NonNullable<DrivePort["getEntry"]>>(async () => detail(folder));
    const { toolbar } = renderFiles({ namesTaken, getEntry });
    const { input, submit } = await openCreate(toolbar);

    fireEvent.change(input, { target: { value: "旅行" } });
    await waitFor(() => expect(pending).toHaveLength(1));
    fireEvent.change(input, { target: { value: "说明" } });
    await waitFor(() => expect(pending).toHaveLength(2));
    expect(pending.map((item) => item.name)).toEqual(["旅行", "说明"]);

    await act(async () => { pending[1]!.resolve(notTaken("说明(1)")); });
    await act(async () => { pending[0]!.resolve(taken("travel", "旅行(1)")); });

    expect(screen.queryByText("此文件夹中已有同名文件夹。")).toBeNull();
    expect(getEntry).not.toHaveBeenCalled();
    expect(submit).not.toBeDisabled();
  });

  const entryChangeCases: [string, () => Promise<DriveEntryDetail>][] = [
    // The provider maps PikPak's "already in recycler" answer to the same code (transport_classify.rs).
    ["gone or in the trash", () => Promise.reject({ code: "drive_not_found", messageKey: "drive.not_found", retry: "none" })],
    ["renamed", () => Promise.resolve(detail(folder, null, "新旅行"))],
    ["moved", () => Promise.resolve(detail(folder, "other-folder"))],
    ["kind changed", () => Promise.resolve(detail({ ...folder, kind: "file", category: "doc" }))],
  ];
  it.each(entryChangeCases)("removes the hint when the entry is %s", async (_label, getEntryImpl) => {
    let openGate!: () => void;
    const gate = new Promise<void>((resolve) => { openGate = resolve; });
    const namesTaken = vi.fn<NamesTakenLookup>(async () => taken("travel", "旅行(1)"));
    const getEntry = vi.fn<NonNullable<DrivePort["getEntry"]>>(async () => {
      await gate;
      return getEntryImpl();
    });
    const { toolbar } = renderFiles({ namesTaken, getEntry });
    const { input, submit } = await openCreate(toolbar);

    fireEvent.change(input, { target: { value: "旅行" } });
    expect(await screen.findByText("此文件夹中已有同名文件夹。")).toBeVisible();
    expect(submit).toBeDisabled();
    await act(async () => { openGate(); });
    await waitFor(() => expect(screen.queryByText("此文件夹中已有同名文件夹。")).toBeNull());
    expect(submit).not.toBeDisabled();
  });

  it("keeps the hint and enables the button when the confirmation read fails", async () => {
    const namesTaken = vi.fn<NamesTakenLookup>(async () => taken("travel", "旅行(1)"));
    const getEntry = vi.fn<NonNullable<DrivePort["getEntry"]>>(async () => {
      throw { code: "network", messageKey: "drive.network_error", retry: "manual" };
    });
    const { toolbar } = renderFiles({ namesTaken, getEntry });
    const { input, submit } = await openCreate(toolbar);

    fireEvent.change(input, { target: { value: "旅行" } });
    expect(await screen.findByText("此文件夹中已有同名文件夹。")).toBeVisible();
    await waitFor(() => expect(getEntry).toHaveBeenCalledTimes(1));
    await act(async () => { await Promise.resolve(); });
    expect(screen.getByText("此文件夹中已有同名文件夹。")).toBeVisible();
    expect(submit).not.toBeDisabled();
  });

  it("rename sends the entry id and kind and uses the file text", async () => {
    const namesTaken = vi.fn<NamesTakenLookup>(async () => taken("clip", "视频(1)"));
    const getEntry = vi.fn<NonNullable<DrivePort["getEntry"]>>(async () => detail(clip));
    renderFiles({ namesTaken, getEntry });
    const { input, submit } = await openRename(/说明/);

    fireEvent.change(input, { target: { value: "视频" } });
    expect(await screen.findByText("此文件夹中已有同名文件。")).toBeVisible();
    expect(screen.getByRole("button", { name: "改用建议名称：视频(1)" })).toBeVisible();
    expect(submit).toBeDisabled();
    expect(namesTaken).toHaveBeenCalledWith({
      expectedSessionId: "s", parentId: null, renameEntryId: "doc", items: [{ name: "视频", kind: "file" }],
    });
  });

  it("keeps a server name_conflict in the card and prefers the lookup suggestion", async () => {
    const namesTaken = vi.fn<NamesTakenLookup>(async () => notTaken("新目录(1)"));
    const createFolder = vi.fn<NonNullable<DrivePort["createFolder"]>>(async () => ({
      status: "name_conflict", suggestedName: "新目录(9)",
    }));
    const onPublishFeedback = vi.fn();
    const { toolbar } = renderFiles({ namesTaken, createFolder, onPublishFeedback });
    const { input, submit } = await openCreate(toolbar);

    fireEvent.change(input, { target: { value: "新目录" } });
    await waitFor(() => expect(namesTaken).toHaveBeenCalledTimes(1));
    await act(async () => { await Promise.resolve(); });
    fireEvent.click(submit);
    // LC-128: the dialog closes with the press and comes back with the answer.
    expect(screen.queryByRole("dialog", { name: "新建文件夹" })).toBeNull();

    expect(await screen.findByText("此文件夹中已有同名文件夹。")).toBeVisible();
    const again = within(screen.getByRole("dialog", { name: "新建文件夹" }));
    expect(await again.findByRole("button", { name: "改用建议名称：新目录(1)" })).toBeVisible();
    expect(again.getByRole("textbox")).toHaveValue("新目录");
    expect(again.getByRole("button", { name: "创建" })).toBeDisabled();
    expect(onPublishFeedback).not.toHaveBeenCalled();

    fireEvent.change(again.getByRole("textbox"), { target: { value: "另一个" } });
    await waitFor(() => expect(screen.queryByText("此文件夹中已有同名文件夹。")).toBeNull());
    await waitFor(() => expect(again.getByRole("button", { name: "创建" })).not.toBeDisabled());
  });

  it("keeps another write failure in the card with its text and calls no page handler", async () => {
    const createFolder = vi.fn<NonNullable<DrivePort["createFolder"]>>(async () => {
      throw { code: "drive.mutation_failed", messageKey: "drive.mutation_failed", retry: "manual" };
    });
    const onPublishFeedback = vi.fn();
    const onSessionChanged = vi.fn();
    const { toolbar } = renderFiles({ createFolder, onPublishFeedback, onSessionChanged });
    const { input, submit } = await openCreate(toolbar);

    fireEvent.change(input, { target: { value: "新目录" } });
    fireEvent.click(submit);
    expect(screen.queryByRole("dialog", { name: "新建文件夹" })).toBeNull();
    expect(await screen.findByText("操作失败，未产生变更，请重试。")).toBeVisible();
    const again = within(screen.getByRole("dialog", { name: "新建文件夹" }));
    expect(again.getByRole("textbox")).toHaveValue("新目录");
    expect(again.getByRole("button", { name: "创建" })).not.toBeDisabled();
    expect(onPublishFeedback).not.toHaveBeenCalled();
    expect(onSessionChanged).not.toHaveBeenCalled();

    fireEvent.click(again.getByRole("button", { name: "创建" }));
    await waitFor(() => expect(createFolder).toHaveBeenCalledTimes(2));
  });

  it("sends only a changed session to the page handler", async () => {
    const createFolder = vi.fn<NonNullable<DrivePort["createFolder"]>>(async () => {
      throw { code: "session_changed", messageKey: "session.changed", retry: "none" };
    });
    const onPublishFeedback = vi.fn();
    const onSessionChanged = vi.fn();
    const { toolbar } = renderFiles({ createFolder, onPublishFeedback, onSessionChanged });
    const { input, submit } = await openCreate(toolbar);

    fireEvent.change(input, { target: { value: "新目录" } });
    fireEvent.click(submit);
    await waitFor(() => expect(onSessionChanged).toHaveBeenCalledWith(
      { code: "session_changed", messageKey: "session.changed", retry: "none" }, "s",
    ));
    expect(onPublishFeedback).not.toHaveBeenCalled();
  });
});
