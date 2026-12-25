import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { ArchivePreviewPage } from "../../src/features/archive";
import type { ArchiveEntry, ArchivePort } from "../../src/features/archive";

const sessionId = "session-1";

const entry = (path: string, isDirectory = false, sizeBytes = 128): ArchiveEntry => ({
  path, isDirectory, sizeBytes, modifiedAt: null,
});

function page(entries: ArchiveEntry[], nextCursor: string | null = null, encrypted = false) {
  return { archiveName: "归档包.zip", encrypted, passwordRequired: encrypted, usesDefaultDestination: false, entries, nextCursor };
}

function fakeArchive(overrides: Partial<ArchivePort> = {}): ArchivePort {
  return {
    listEntries: vi.fn().mockResolvedValue(page([])),
    issueOperationId: vi.fn().mockResolvedValue("op-1"),
    startExtract: vi.fn().mockResolvedValue({ operationId: "op-1", extractId: "job-1", state: "extracting" }),
    getStatus: vi.fn().mockResolvedValue({ state: "completed", completedCount: 0, totalCount: 0, extractId: "job-1" }),
    ...overrides,
  };
}

const listFolders = vi.fn().mockResolvedValue({
  items: [{ id: "target-1", name: "解压输出", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null }],
  nextCursor: null,
});

function renderArchive(port: ArchivePort, options: { canExtract?: boolean; withFolders?: boolean } = {}) {
  const onBack = vi.fn();
  const onOpenFolder = vi.fn();
  const view = render(
    <ArchivePreviewPage
      sessionId={sessionId}
      archiveFileId="fixture-archive-1"
      archiveName="配乐参考.zip"
      port={port}
      canExtract={options.canExtract ?? true}
      listFolders={options.withFolders === false ? undefined : listFolders}
      onBack={onBack}
      onOpenFolder={onOpenFolder}
      onSessionChanged={vi.fn()}
    />,
  );
  return { view, onBack, onOpenFolder };
}

it("pages entries, rejects hostile paths, keeps selection and navigates breadcrumbs by keyboard", async () => {
  const rootFirst = page([entry("docs", true), entry("readme.txt"), entry("../escape.bin")], "3");
  const rootSecond = page([entry("notes.md"), entry("C:evil.exe")], null);
  const docs = page([entry("docs/guide.pdf")]);
  const listEntries = vi.fn().mockImplementation((input: { innerPath: string | null; cursor?: string | null }) => {
    if (input.innerPath === "docs") return Promise.resolve(docs);
    return Promise.resolve(input.cursor ? rootSecond : rootFirst);
  });
  const port = fakeArchive({ listEntries });
  const user = userEvent.setup();
  renderArchive(port);
  expect(await screen.findByText("已加载 2 项")).toBeVisible();
  expect(screen.getByText("已忽略不安全的压缩包路径。")).toBeVisible();
  expect(screen.queryByText("escape.bin")).toBeNull();
  expect(screen.getByText("已选 2 项")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "加载更多" }));
  expect(await screen.findByText("已加载 3 项")).toBeVisible();
  expect(screen.queryByText("evil.exe")).toBeNull();
  expect(screen.getByText("已选 3 项")).toBeVisible();
  await user.click(screen.getByRole("checkbox", { name: "取消选择 readme.txt" }));
  expect(screen.getByText("已选 2 项")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "全选" }));
  expect(screen.getByText("已选 3 项")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "打开 docs" }));
  expect(await screen.findByText("guide.pdf")).toBeVisible();
  await waitFor(() => expect(listEntries).toHaveBeenLastCalledWith(expect.objectContaining({
    expectedSessionId: sessionId, archiveFileId: "fixture-archive-1", innerPath: "docs",
  })));
  const breadcrumb = screen.getByRole("navigation", { name: "压缩包路径" });
  breadcrumb.focus();
  fireEvent.keyDown(breadcrumb, { key: "Backspace" });
  await waitFor(() => expect(listEntries).toHaveBeenLastCalledWith(expect.objectContaining({ innerPath: null })));
  expect(await screen.findByText("readme.txt")).toBeVisible();
  expect(within(breadcrumb).queryByRole("button", { name: "docs" })).toBeNull();
});

it("keeps the password transient, unlocks on retry and extracts with the issued operationId", async () => {
  const entries = [entry("secret.txt"), entry("cover.jpg")];
  const listEntries = vi.fn().mockImplementation((input: { password: string | null }) => {
    if (input.password === null) {
      return Promise.reject({ code: "archive_password_required", messageKey: "archive.password_required", retry: "manual" });
    }
    if (input.password !== "right") {
      return Promise.reject({ code: "archive_password_incorrect", messageKey: "archive.password_incorrect", retry: "manual" });
    }
    return Promise.resolve(page(entries, null, true));
  });
  const issueOperationId = vi.fn().mockResolvedValue("op-42");
  const startExtract = vi.fn().mockResolvedValue({ operationId: "op-42", extractId: "job-42", state: "extracting" });
  const getStatus = vi.fn().mockResolvedValue({
    state: "completed", completedCount: 2, totalCount: 2, extractId: "job-42",
  });
  const port = fakeArchive({ listEntries, issueOperationId, startExtract, getStatus });
  const { onOpenFolder, onBack } = renderArchive(port);
  const user = userEvent.setup();
  expect(await screen.findByText("该压缩包已加密")).toBeVisible();
  expect(listEntries).toHaveBeenLastCalledWith(expect.objectContaining({ password: null }));
  await user.click(screen.getByRole("button", { name: "输入密码" }));
  let dialog = await screen.findByRole("dialog", { name: "在线解压 · 需要密码" });
  await user.type(within(dialog).getByLabelText("压缩包密码"), "bad");
  await user.click(within(dialog).getByRole("button", { name: "解锁" }));
  dialog = await screen.findByRole("dialog", { name: "在线解压 · 需要密码" });
  expect(await within(dialog).findByText("密码不正确，请重新输入。")).toBeVisible();
  expect(listEntries).toHaveBeenLastCalledWith(expect.objectContaining({ password: "bad" }));
  expect((within(dialog).getByLabelText("压缩包密码") as HTMLInputElement).value).toBe("");
  await user.type(within(dialog).getByLabelText("压缩包密码"), "right");
  await user.click(within(dialog).getByRole("button", { name: "解锁" }));
  expect(await screen.findByText("secret.txt")).toBeVisible();
  expect(screen.queryByRole("dialog", { name: "在线解压 · 需要密码" })).toBeNull();
  expect(listEntries).toHaveBeenLastCalledWith(expect.objectContaining({ password: "right" }));
  expect(document.body.textContent).not.toContain("right");

  await user.click(screen.getByRole("button", { name: "解压" }));
  const picker = await screen.findByRole("dialog", { name: "选择解压位置" });
  expect(within(picker).queryByRole("option", { name: "根目录" })).toBeNull();
  await user.click(await within(picker).findByRole("option", { name: "解压输出" }));
  await user.click(within(picker).getByRole("button", { name: "解压到此处" }));
  const confirm = await screen.findByRole("region", { name: "在线解压" });
  expect(within(confirm).getByText("已选 2 项")).toBeVisible();
  expect(within(confirm).getByText("将解压到「解压输出」。")).toBeVisible();
  await user.click(within(confirm).getByRole("button", { name: "确认解压" }));
  await waitFor(() => expect(startExtract).toHaveBeenCalledTimes(1));
  expect(issueOperationId).toHaveBeenCalledExactlyOnceWith({
    expectedSessionId: sessionId,
    archiveFileId: "fixture-archive-1",
    targetFolderId: "target-1",
    selectedPaths: ["secret.txt", "cover.jpg"],
  });
  expect(startExtract).toHaveBeenCalledExactlyOnceWith({
    expectedSessionId: sessionId,
    operationId: "op-42",
    archiveFileId: "fixture-archive-1",
    targetFolderId: "target-1",
    selectedPaths: ["secret.txt", "cover.jpg"],
    password: "right",
  });
  expect(issueOperationId.mock.invocationCallOrder[0]!).toBeLessThan(startExtract.mock.invocationCallOrder[0]!);
  expect(await screen.findByText("解压任务 · 处理中")).toBeVisible();
  expect(await screen.findByText("解压完成", {}, { timeout: 3000 })).toBeVisible();
  expect(getStatus).toHaveBeenCalledWith({ expectedSessionId: sessionId, operationId: "op-42" });
  await user.click(screen.getByRole("button", { name: "查看处理结果" }));
  expect(onOpenFolder).toHaveBeenCalledExactlyOnceWith("target-1");
  await user.click(screen.getAllByRole("button", { name: "返回文件" })[0]!);
  expect(onBack).toHaveBeenCalledTimes(1);
});

it("reports an unavailable target when folder selection is not supported", async () => {
  const port = fakeArchive({
    listEntries: vi.fn().mockResolvedValue(page([entry("readme.txt")])),
  });
  renderArchive(port, { withFolders: false });
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  expect(await screen.findByText("当前环境无法选择解压位置。")).toBeVisible();
});

it("LC-29 submits archive password when pressing Enter in the password field", async () => {
  const listEntries = vi.fn().mockImplementation((input: { password: string | null }) => {
    if (input.password === null) {
      return Promise.reject({ code: "archive_password_required", messageKey: "archive.password_required", retry: "manual" });
    }
    return Promise.resolve(page([entry("secret.txt")], null, true));
  });
  renderArchive(fakeArchive({ listEntries }));
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "输入密码" }));
  const dialog = await screen.findByRole("dialog", { name: "在线解压 · 需要密码" });
  const input = within(dialog).getByLabelText("压缩包密码");
  await user.type(input, "right{Enter}");
  expect(await screen.findByText("secret.txt")).toBeVisible();
  expect(listEntries).toHaveBeenLastCalledWith(expect.objectContaining({ password: "right" }));
});

it("LC-30(d) renders shared entry icons by archive entry type", async () => {
  const port = fakeArchive({
    listEntries: vi.fn().mockResolvedValue(page([
      entry("docs", true),
      entry("movie.mp4"),
      entry("cover.jpg"),
      entry("song.mp3"),
      entry("part.zip"),
      entry("readme.txt"),
      entry("blob.bin"),
    ])),
  });
  renderArchive(port);
  expect(await screen.findByText("movie.mp4")).toBeVisible();
  const list = screen.getByRole("list", { name: "压缩包条目列表" });
  const rows = within(list).getAllByRole("listitem");
  const tiles = rows.map((row) => row.querySelector(".mp-task-tile")?.className ?? "");
  expect(tiles).toEqual([
    expect.stringContaining("mp-tile-folder"),
    expect.stringContaining("mp-tile-video"),
    expect.stringContaining("mp-tile-image"),
    expect.stringContaining("mp-tile-audio"),
    expect.stringContaining("mp-tile-archive"),
    expect.stringContaining("mp-tile-doc"),
    expect.stringContaining("mp-tile-other"),
  ]);
});
