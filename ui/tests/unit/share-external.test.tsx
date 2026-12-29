import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ExternalSharePage } from "../../src/features/shares";
import type { ResolveShare, SharedFolderPage } from "../../src/features/shares/state/types";
import { sharePort } from "./share-fixture";
import { addStylesheets } from "./stylesheet-helpers";

const snapshot: ResolveShare = {
  status: "ok",
  snapshot: {
    handle: "h1",
    titleLabel: "夏日旅行",
    items: [{ id: "shared:h1:a", kind: "file", category: "doc", name: "文件 A", sizeBytes: 1024 }],
  },
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

it("keeps the passcode draft after rejection and resolves without saving", async () => {
  const resolve = vi.fn().mockResolvedValueOnce({ status: "passcode_required" })
    .mockRejectedValueOnce({ code: "passcode_invalid", retry: "manual", messageKey: "share.passcode_invalid" })
    .mockResolvedValueOnce(snapshot);
  const save = vi.fn();
  render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve, save })}
    onBack={vi.fn()} onContentRevision={vi.fn()} />);
  const passcode = await screen.findByLabelText("提取码");
  fireEvent.change(passcode, { target: { value: "1111" } });
  fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
  expect(await screen.findByText("提取码不正确，请重新输入。")).toBeVisible();
  expect(passcode).toHaveValue("1111");
  fireEvent.change(passcode, { target: { value: "2468" } });
  fireEvent.click(screen.getByRole("button", { name: "查看文件" }));
  expect(await screen.findByRole("option", { name: /文件 A/ })).toBeVisible();
  expect(save).not.toHaveBeenCalled();
});

for (const [reason, title] of [["expired", "分享已过期"], ["revoked", "分享已撤销"], ["not_found", "分享不存在"]]) {
  it(`displays ${reason} with no save action`, async () => {
    const resolve = vi.fn().mockResolvedValue({ status: "unavailable", reason });
    const save = vi.fn();
    render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve, save })}
      onBack={vi.fn()} onContentRevision={vi.fn()} />);
    expect(await screen.findByRole("heading", { name: title })).toBeVisible();
    expect(screen.queryByRole("button", { name: "保存到网盘" })).not.toBeInTheDocument();
    expect(save).not.toHaveBeenCalled();
  });
}

it("lc117 the notice names the folder and opens it", async () => {
  const save = vi.fn(async () => ({
    results: [{ entryId: "shared:h1:a", name: "文件 A", outcome: "succeeded" as const }],
    savedCount: 1,
    targetPathLabel: "全部文件",
    createdIds: ["new-a"],
    landedFolder: { id: null, name: "全部文件" },
    moveFailed: false,
  }));
  const publish = vi.fn();
  const open = vi.fn();
  const back = vi.fn();
  render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={back} onContentRevision={vi.fn()} onOpenFolder={open} onPublishFeedback={publish} />);
  await screen.findByRole("option", { name: /文件 A/ });
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  await waitFor(() => expect(publish).toHaveBeenCalledExactlyOnceWith("已保存到「全部文件」", expect.objectContaining({ label: "查看文件夹" })));
  publish.mock.calls[0]![1].onClick();
  expect(open).toHaveBeenCalledWith(null, "全部文件");
  expect(back).not.toHaveBeenCalled();
  expect(document.querySelector(".mp-toast")).toBeNull();
});

it("lc117 without a landing folder the save notice has no action", async () => {
  const save = vi.fn(async () => ({
    results: [{ entryId: "shared:h1:a", name: "文件 A", outcome: "succeeded" as const }],
    savedCount: 1,
    targetPathLabel: "全部文件",
    createdIds: ["new-a"],
    landedFolder: null,
    moveFailed: false,
  }));
  const publish = vi.fn();
  render(<ExternalSharePage shareCode="DEMO-external" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} onPublishFeedback={publish} />);
  await saveToRoot();
  await waitFor(() => expect(publish).toHaveBeenCalledExactlyOnceWith("已保存到网盘", undefined));
  expect(publish.mock.calls[0]![1]).toBeUndefined();
});

it("LC-26 displays own-share message without blaming the target folder when saving own share", async () => {
  const save = vi.fn().mockRejectedValue({ code: "share_restore_own", messageKey: "share.restore_own", retry: "none" });
  render(<ExternalSharePage shareCode="OWN-1" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />);
  await screen.findByRole("option", { name: /文件 A/ });
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  expect(await screen.findByText("这是你自己的分享，文件已在你的云盘中。")).toBeVisible();
});

it("UI-66 the notice keeps the distance of the shared notice from the list above it", () => {
  const removeStyles = addStylesheets("components/styles/components/notice-card.css", "features/shares/shares.css");
  document.body.insertAdjacentHTML("beforeend",
    '<ul class="mp-external-items"></ul><div class="mp-notice-card mp-inline-notice"></div>');
  const gap = (selector: string) => getComputedStyle(document.querySelector(selector)!).marginBottom;
  expect(gap(".mp-external-items")).toBe(gap(".mp-inline-notice"));
  expect(gap(".mp-external-items")).toBe("12px");
  document.querySelectorAll(".mp-external-items, .mp-inline-notice").forEach((node) => node.remove());
  removeStyles();
});

async function saveToRoot() {
  const button = await screen.findByRole("button", { name: "保存到网盘" });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
}

function failedAnswer(ids = ["new-a"]) {
  return {
    results: [{ entryId: "shared:h1:a", name: "文件 A", outcome: "succeeded" as const }],
    savedCount: 1,
    targetPathLabel: "全部文件",
    createdIds: ids,
    landedFolder: { id: "landing", name: "Pack From Shared" },
    moveFailed: true,
  };
}

it("lc117 a failed move can be tried again without a second save", async () => {
  const save = vi.fn(async () => failedAnswer());
  const moveAnswer = { results: [{ entryId: "new-a", name: "文件 A", outcome: "succeeded" as const }], targetLabel: "全部文件" };
  let finishMove!: (value: typeof moveAnswer) => void;
  const move = vi.fn(() => new Promise<typeof moveAnswer>((resolve) => { finishMove = resolve; }));
  const publish = vi.fn();
  const open = vi.fn();
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} moveEntries={move} onOpenFolder={open}
    onBack={vi.fn()} onContentRevision={vi.fn()} onPublishFeedback={publish} />);
  await saveToRoot();
  expect(await screen.findByText("已保存到「Pack From Shared」，没能移到「全部文件」")).toBeVisible();
  expect(publish).not.toHaveBeenCalled();
  expect(move).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "再试一次" }));
  await waitFor(() => expect(move).toHaveBeenCalledOnce());
  expect(screen.getByRole("button", { name: "再试一次" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "再试一次" })).toHaveAttribute("aria-busy", "true");
  finishMove(moveAnswer);
  await waitFor(() => expect(publish).toHaveBeenCalledWith("已保存到「全部文件」", expect.any(Object)));
  expect(move).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["new-a"], targetFolderId: null }));
  expect(save).toHaveBeenCalledTimes(1);
  expect(screen.queryByText("已保存到「Pack From Shared」，没能移到「全部文件」")).toBeNull();
  publish.mock.calls[0]![1].onClick();
  expect(open).toHaveBeenCalledWith(null, "全部文件");
});

it("lc117 without new ids there is no second try", async () => {
  const open = vi.fn();
  const moveEntries = vi.fn();
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save: vi.fn(async () => failedAnswer([])) })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} moveEntries={moveEntries} onOpenFolder={open}
    onBack={vi.fn()} onContentRevision={vi.fn()} />);
  await saveToRoot();
  fireEvent.click(await screen.findByRole("button", { name: "查看文件夹" }));
  expect(screen.queryByRole("button", { name: "再试一次" })).toBeNull();
  expect(moveEntries).not.toHaveBeenCalled();
  expect(open).toHaveBeenCalledWith("landing", "Pack From Shared");
});

it("lc117 the notice after a reconcile never goes back", async () => {
  const back = vi.fn();
  const publish = vi.fn();
  const save = vi.fn(async () => ({
    ...failedAnswer(),
    moveFailed: false,
    results: [{ entryId: "shared:h1:a", name: "文件 A", outcome: "unknown" as const, operationId: "receipt" }],
  }));
  const reconcile = vi.fn(async () => ({ status: "resolved" as const, results: [{ entryId: "shared:h1:a", name: "文件 A", outcome: "succeeded" as const }] }));
  const open = vi.fn();
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => snapshot), save, reconcile })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onOpenFolder={open} onBack={back}
    onContentRevision={vi.fn()} onPublishFeedback={publish} />);
  await saveToRoot();
  fireEvent.click(await screen.findByRole("button", { name: /核对/ }));
  await waitFor(() => expect(publish).toHaveBeenCalled());
  publish.mock.calls[0]![1].onClick();
  expect(open).toHaveBeenCalledWith("landing", "Pack From Shared");
  expect(back).not.toHaveBeenCalled();
});

it("lc116 a folder opens and back goes one level up", async () => {
  const onBack = vi.fn();
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "夏日旅行",
      items: [
        { id: "shared:h1:folder", kind: "folder", category: "folder", name: "旅行照片", sizeBytes: null },
        { id: "shared:h1:pdf", kind: "file", category: "doc", name: "行程计划.pdf", sizeBytes: 1024 },
      ],
    },
  };
  const browse = vi.fn(async ({ parentId }: { parentId?: string | null }): Promise<SharedFolderPage> => {
    if (parentId === "shared:h1:folder") {
      return {
        items: [{ id: "shared:h1:pic", kind: "file", category: "image", name: "海湾清晨.jpg", sizeBytes: 4096 }],
        nextCursor: null,
      };
    }
    return { items: root.snapshot.items, nextCursor: null };
  });
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => root), browse })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={onBack} onContentRevision={vi.fn()} />);

  const folderItem = await screen.findByRole("option", { name: /旅行照片/ });
  expect(screen.getByRole("navigation", { name: "分享路径" })).toHaveTextContent("分享/夏日旅行");
  fireEvent.doubleClick(folderItem);

  expect(await screen.findByRole("option", { name: /海湾清晨\.jpg/ })).toBeVisible();
  expect(screen.getByRole("navigation", { name: "分享路径" })).toHaveTextContent("分享/夏日旅行/旅行照片");
  expect(browse).toHaveBeenCalledWith(expect.objectContaining({ handle: "h1", parentId: "shared:h1:folder" }));

  // Back goes one level up without leaving the share page.
  fireEvent.click(screen.getByRole("button", { name: "返回文件列表" }));
  expect(await screen.findByRole("option", { name: /旅行照片/ })).toBeVisible();
  expect(onBack).not.toHaveBeenCalled();

  // Back at the first level leaves the page.
  fireEvent.click(screen.getByRole("button", { name: "返回文件列表" }));
  expect(onBack).toHaveBeenCalledTimes(1);
});

it("lc116 an old answer never replaces a newer folder", async () => {
  const first = deferred<SharedFolderPage>();
  const second = deferred<SharedFolderPage>();
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "夏日旅行",
      items: [
        { id: "shared:h1:f1", kind: "folder", category: "folder", name: "目录一", sizeBytes: null },
        { id: "shared:h1:f2", kind: "folder", category: "folder", name: "目录二", sizeBytes: null },
      ],
    },
  };
  const browse = vi.fn(({ parentId }: { parentId?: string | null }) => {
    if (parentId === "shared:h1:f1") return first.promise;
    if (parentId === "shared:h1:f2") return second.promise;
    return Promise.resolve({ items: root.snapshot.items, nextCursor: null });
  });
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => root), browse })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />);

  fireEvent.doubleClick(await screen.findByRole("option", { name: /目录一/ }));
  fireEvent.click(screen.getByRole("button", { name: "返回文件列表" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: /目录二/ }));

  second.resolve({ items: [{ id: "shared:h1:new", kind: "file", category: "image", name: "新文件.jpg", sizeBytes: 100 }], nextCursor: null });
  expect(await screen.findByRole("option", { name: /新文件\.jpg/ })).toBeVisible();

  first.resolve({ items: [{ id: "shared:h1:old", kind: "file", category: "image", name: "旧文件.jpg", sizeBytes: 100 }], nextCursor: null });
  await waitFor(() => expect(screen.getByRole("option", { name: /新文件\.jpg/ })).toBeVisible());
  expect(screen.queryByRole("option", { name: /旧文件\.jpg/ })).not.toBeInTheDocument();
});

it("lc116 saving takes the selection or the whole level", async () => {
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "夏日旅行",
      items: [
        { id: "shared:h1:a", kind: "file", category: "image", name: "图一.jpg", sizeBytes: 100 },
        { id: "shared:h1:b", kind: "file", category: "video", name: "视频.mp4", sizeBytes: 200 },
      ],
    },
  };
  const save = vi.fn(async ({ itemIds }: { itemIds: string[] }) => ({
    results: itemIds.map((id) => ({ entryId: id, name: id, outcome: "succeeded" as const })),
    savedCount: itemIds.length,
    targetPathLabel: "全部文件",
    createdIds: itemIds.map((id) => `new-${id}`),
    landedFolder: { id: null, name: "全部文件" },
    moveFailed: false,
  }));
  render(<ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => root), save })}
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />);

  // Without selection, save takes the whole open level.
  await screen.findByRole("option", { name: /图一\.jpg/ });
  await saveToRoot();
  await waitFor(() => expect(save).toHaveBeenLastCalledWith(expect.objectContaining({
    itemIds: ["shared:h1:a", "shared:h1:b"],
  })));

  // With selection, save takes only the selected entry.
  fireEvent.click(screen.getByRole("option", { name: /视频\.mp4/ }));
  await saveToRoot();
  await waitFor(() => expect(save).toHaveBeenLastCalledWith(expect.objectContaining({
    itemIds: ["shared:h1:b"],
  })));
});

it("lc116 no star and no drive action on shared files", async () => {
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "夏日旅行",
      items: [
        { id: "shared:h1:folder", kind: "folder", category: "folder", name: "旅行照片", sizeBytes: null },
        { id: "shared:h1:pic", kind: "file", category: "image", name: "海湾清晨.jpg", sizeBytes: 4096 },
      ],
    },
  };
  const { container } = render(
    <ExternalSharePage shareCode="DEMO" sessionId="session" port={sharePort({ resolve: vi.fn(async () => root) })}
      listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />,
  );

  await screen.findByRole("option", { name: /旅行照片/ });
  expect(screen.queryByText("可预览")).not.toBeInTheDocument();
  expect(screen.queryByText("—")).not.toBeInTheDocument();
  expect(container.querySelector(".mp-card-star, .mp-row-star")).toBeNull();
  expect(screen.queryByRole("button", { name: /星标|重命名|移到回收站|删除|移动|复制/ })).not.toBeInTheDocument();

  // Blank-area context menu has no drive-mutating entries either.
  fireEvent.contextMenu(container.querySelector(".mp-external-share")!);
  const menu = await screen.findByRole("menu", { name: "来自分享的文件空白处操作" });
  expect(within(menu).queryByText(/新建文件夹|星标|重命名|移到回收站|删除|移动|复制/)).not.toBeInTheDocument();
});

it("lc116 a picture and a film of a share open the viewer", async () => {
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "夏日旅行",
      items: [
        { id: "shared:h1:pic", kind: "file", category: "image", name: "海湾清晨.jpg", sizeBytes: 4096 },
        { id: "shared:h1:vid", kind: "file", category: "video", name: "灯塔远眺.mp4", sizeBytes: 10240 },
        { id: "shared:h1:aud", kind: "file", category: "audio", name: "海浪声.mp3", sizeBytes: 2048 },
        { id: "shared:h1:txt", kind: "file", category: "doc", name: "说明.txt", sizeBytes: 512 },
      ],
    },
  };
  const onOpenMedia = vi.fn();
  render(
    <ExternalSharePage
      shareCode="DEMO"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => root) })}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
      onOpenMedia={onOpenMedia}
    />,
  );

  const pic = await screen.findByRole("option", { name: /海湾清晨\.jpg/ });
  fireEvent.doubleClick(pic);
  expect(onOpenMedia).toHaveBeenLastCalledWith(expect.objectContaining({ id: "shared:h1:pic", category: "image" }));

  const vid = screen.getByRole("option", { name: /灯塔远眺\.mp4/ });
  fireEvent.doubleClick(vid);
  expect(onOpenMedia).toHaveBeenLastCalledWith(expect.objectContaining({ id: "shared:h1:vid", category: "video" }));

  const aud = screen.getByRole("option", { name: /海浪声\.mp3/ });
  fireEvent.doubleClick(aud);
  expect(onOpenMedia).toHaveBeenLastCalledWith(expect.objectContaining({ id: "shared:h1:aud", category: "audio" }));

  const txt = screen.getByRole("option", { name: /说明\.txt/ });
  fireEvent.doubleClick(txt);
  expect(onOpenMedia).toHaveBeenLastCalledWith(expect.objectContaining({ id: "shared:h1:txt", category: "doc" }));
});

it("lc116 other files offer to be saved first", async () => {
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "夏日旅行",
      items: [
        { id: "shared:h1:pic", kind: "file", category: "image", name: "海湾清晨.jpg", sizeBytes: 4096 },
        { id: "shared:h1:pdf", kind: "file", category: "doc", name: "行程计划.pdf", sizeBytes: 1024 },
      ],
    },
  };
  const onOpenMedia = vi.fn();
  const save = vi.fn(async () => ({
    results: [{ entryId: "shared:h1:pdf", name: "行程计划.pdf", outcome: "succeeded" as const }],
    savedCount: 1,
    targetPathLabel: "全部文件",
    createdIds: ["new-pdf"],
    landedFolder: { id: null, name: "全部文件" },
    moveFailed: false,
  }));
  render(
    <ExternalSharePage
      shareCode="DEMO"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => root), save })}
      listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
      onOpenMedia={onOpenMedia}
    />,
  );

  const pdf = await screen.findByRole("option", { name: /行程计划\.pdf/ });
  fireEvent.doubleClick(pdf);
  expect(onOpenMedia).not.toHaveBeenCalled();

  expect(await screen.findByText("转存后才能打开")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "转存" }));

  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  await waitFor(() => expect(save).toHaveBeenCalledWith(expect.objectContaining({
    itemIds: ["shared:h1:pdf"],
    itemNames: ["行程计划.pdf"],
  })));
});

it("lc116 saving in a sub-folder sends ids and names of that level", async () => {
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "夏日旅行",
      items: [
        { id: "shared:h1:folder", kind: "folder", category: "folder", name: "旅行照片", sizeBytes: null },
      ],
    },
  };
  const browse = vi.fn(async ({ parentId }: { parentId?: string | null }): Promise<SharedFolderPage> => {
    if (parentId === "shared:h1:folder") {
      return {
        items: [
          { id: "shared:h1:sub-1", kind: "file", category: "image", name: "海湾清晨.jpg", sizeBytes: 4096 },
          { id: "shared:h1:sub-2", kind: "file", category: "video", name: "灯塔远眺.mp4", sizeBytes: 8192 },
        ],
        nextCursor: null,
      };
    }
    return { items: root.snapshot.items, nextCursor: null };
  });
  const save = vi.fn(async ({ itemIds, itemNames }: { itemIds: string[]; itemNames?: string[] | null }) => ({
    results: itemIds.map((id, i) => ({ entryId: id, name: itemNames?.[i] ?? id, outcome: "succeeded" as const })),
    savedCount: itemIds.length,
    targetPathLabel: "全部文件",
    createdIds: itemIds.map((id) => `new-${id}`),
    landedFolder: { id: null, name: "全部文件" },
    moveFailed: false,
  }));
  render(
    <ExternalSharePage
      shareCode="DEMO"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => root), browse, save })}
      listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );

  fireEvent.doubleClick(await screen.findByRole("option", { name: /旅行照片/ }));
  await screen.findByRole("option", { name: /海湾清晨\.jpg/ });
  await saveToRoot();
  await waitFor(() => expect(save).toHaveBeenCalledWith(expect.objectContaining({
    itemIds: ["shared:h1:sub-1", "shared:h1:sub-2"],
    itemNames: ["海湾清晨.jpg", "灯塔远眺.mp4"],
  })));
});

it("lc116 the whole level is read before it is saved", async () => {
  const makeItems = (prefix: string, start: number, count: number) =>
    Array.from({ length: count }, (_, i) => ({
      id: `shared:h1:${prefix}-${start + i}`,
      kind: "file" as const,
      category: "image" as const,
      name: `photo-${start + i}.jpg`,
      sizeBytes: 100,
    }));
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "大图库",
      items: [{ id: "shared:h1:big", kind: "folder", category: "folder", name: "250张", sizeBytes: null }],
    },
  };
  const page1 = makeItems("p", 0, 100);
  const page2 = makeItems("p", 100, 100);
  const page3 = makeItems("p", 200, 50);

  let failPage2 = false;
  const browse = vi.fn(async ({ parentId, cursor }: { parentId?: string | null; cursor?: string | null }): Promise<SharedFolderPage> => {
    if (parentId !== "shared:h1:big") return { items: root.snapshot.items, nextCursor: null };
    if (!cursor) return { items: page1, nextCursor: "c1" };
    if (cursor === "c1") {
      if (failPage2) throw { code: "network_failed", retry: "manual", messageKey: "share.resolve_failed" };
      return { items: page2, nextCursor: "c2" };
    }
    return { items: page3, nextCursor: null };
  });
  const save = vi.fn(async ({ itemIds, itemNames }: { itemIds: string[]; itemNames?: string[] | null }) => ({
    results: itemIds.map((id, i) => ({ entryId: id, name: itemNames?.[i] ?? id, outcome: "succeeded" as const })),
    savedCount: itemIds.length,
    targetPathLabel: "全部文件",
    createdIds: itemIds.map((id) => `new-${id}`),
    landedFolder: { id: null, name: "全部文件" },
    moveFailed: false,
  }));
  const publish = vi.fn();
  const { unmount } = render(
    <ExternalSharePage
      shareCode="DEMO"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => root), browse, save })}
      listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
      onPublishFeedback={publish}
    />,
  );

  fireEvent.doubleClick(await screen.findByRole("option", { name: /250张/ }));
  await screen.findByRole("option", { name: /photo-0\.jpg/ });
  // Clicking 保存到网盘 reads the remaining two pages first, then opens the picker for all 250.
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  expect(browse).toHaveBeenCalledWith(expect.objectContaining({ parentId: "shared:h1:big", cursor: "c1" }));
  expect(browse).toHaveBeenCalledWith(expect.objectContaining({ parentId: "shared:h1:big", cursor: "c2" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
  expect(save.mock.calls[0]![0].itemIds).toHaveLength(250);
  expect(save.mock.calls[0]![0].itemNames).toHaveLength(250);
  await waitFor(() => expect(publish).toHaveBeenCalledTimes(1));

  // A failed page on an uncached level saves nothing and leaves the error on the page.
  unmount();
  save.mockClear();
  failPage2 = true;
  render(
    <ExternalSharePage
      shareCode="DEMO"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => root), browse, save })}
      listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
      onPublishFeedback={publish}
    />,
  );
  fireEvent.doubleClick(await screen.findByRole("option", { name: /250张/ }));
  await screen.findByRole("option", { name: /photo-0\.jpg/ });
  fireEvent.click(screen.getByRole("button", { name: "保存到网盘" }));
  expect(await screen.findByText("无法读取该分享，请重试。")).toBeVisible();
  expect(save).not.toHaveBeenCalled();
  expect(screen.queryByRole("dialog", { name: "保存到网盘" })).toBeNull();
});

it("lc116 going back keeps every row and the place", async () => {
  const all250 = [
    { id: "shared:h1:sub", kind: "folder" as const, category: "folder" as const, name: "子目录", sizeBytes: null },
    ...Array.from({ length: 249 }, (_, i) => ({
      id: `shared:h1:r-${i}`,
      kind: "file" as const,
      category: "image" as const,
      name: `root-${i}.jpg`,
      sizeBytes: 100,
    })),
  ];
  const root: ResolveShare = {
    status: "ok",
    snapshot: {
      handle: "h1",
      titleLabel: "大根目录",
      items: all250,
    },
  };
  const browse = vi.fn(async ({ parentId }: { parentId?: string | null }): Promise<SharedFolderPage> => {
    if (parentId === "shared:h1:sub") {
      return {
        items: [{ id: "shared:h1:leaf", kind: "file", category: "image", name: "leaf.jpg", sizeBytes: 100 }],
        nextCursor: null,
      };
    }
    // Browse returns only the first 100 rows whose ids match the beginning of the 250 in memory.
    return {
      items: all250.slice(0, 100),
      nextCursor: "next-100",
    };
  });

  const save = vi.fn(async ({ itemIds, itemNames }: { itemIds: string[]; itemNames?: string[] | null }) => ({
    results: itemIds.map((id, i) => ({ entryId: id, name: itemNames?.[i] ?? id, outcome: "succeeded" as const })),
    savedCount: itemIds.length,
    targetPathLabel: "全部文件",
    createdIds: itemIds.map((id) => `new-${id}`),
    landedFolder: { id: null, name: "全部文件" },
    moveFailed: false,
  }));

  const scroller = document.createElement("div");
  scroller.className = "mp-content-scroll";
  document.body.appendChild(scroller);
  try {
    render(
      <ExternalSharePage
        shareCode="DEMO"
        sessionId="session"
        port={sharePort({ resolve: vi.fn(async () => root), browse, save })}
        listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
      { container: scroller },
    );

    await screen.findByRole("option", { name: /子目录/ });

    // Record scroll position via scroll listener before leaving the root level.
    Object.defineProperty(scroller, "scrollTop", { value: 420, writable: true, configurable: true });
    fireEvent.scroll(scroller);

    // Open sub-folder: starts at top (0).
    fireEvent.doubleClick(screen.getByRole("option", { name: /子目录/ }));
    await screen.findByRole("option", { name: /leaf\.jpg/ });
    expect(scroller.scrollTop).toBe(0);

    // Go back: browse returns only 100 rows, but all 250 rows stay and scroll position returns to 420.
    fireEvent.click(screen.getByRole("button", { name: "返回文件列表" }));
    await waitFor(() => expect(browse).toHaveBeenCalledWith(expect.objectContaining({ parentId: null })));
    await screen.findByRole("option", { name: /子目录/ });
    expect(scroller.scrollTop).toBe(420);

    // FileList is virtualized in jsdom, so prove all 250 rows remain in memory by saving the level.
    await saveToRoot();
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    expect(save.mock.calls[0]![0].itemIds).toHaveLength(250);
    expect(browse).not.toHaveBeenCalledWith(expect.objectContaining({ cursor: "next-100" }));
  } finally {
    scroller.remove();
  }
});

it("lc116 a page never takes the file of another share", async () => {
  const listFolders = vi.fn(async () => ({ items: [], nextCursor: null }));
  const save = vi.fn();

  // 1. A request for another share's handle is dropped and never opens the picker.
  const consumedOther = vi.fn();
  const { unmount: unmountOther } = render(
    <ExternalSharePage
      shareCode="SHARE-B"
      sessionId="session"
      port={sharePort({
        resolve: vi.fn(async () => ({
          status: "ok" as const,
          snapshot: {
            handle: "h2",
            titleLabel: "另一个分享",
            items: [{ id: "shared:h2:b", kind: "file" as const, category: "image" as const, name: "b.jpg", sizeBytes: 100 }],
          },
        })),
        save,
      })}
      listFolders={listFolders}
      saveSharedRequest={{ token: 1, entryId: "shared:h1:a" }}
      onSaveSharedRequestConsumed={consumedOther}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );
  await screen.findByRole("option", { name: /b\.jpg/ });
  await waitFor(() => expect(consumedOther).toHaveBeenCalledTimes(1));
  expect(screen.queryByRole("dialog", { name: "保存到网盘" })).toBeNull();
  expect(screen.getByText("这个分享已经关闭，请重新打开后再转存")).toBeTruthy();
  unmountOther();

  // 2. A request waiting while still resolving is kept until ok, then opens if the handle matches.
  const pendingResolve = deferred<ResolveShare>();
  const consumedPending = vi.fn();
  const { unmount: unmountPending } = render(
    <ExternalSharePage
      shareCode="SHARE-A"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(() => pendingResolve.promise), save })}
      listFolders={listFolders}
      saveSharedRequest={{ token: 2, entryId: "shared:h1:a" }}
      onSaveSharedRequestConsumed={consumedPending}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );
  expect(consumedPending).not.toHaveBeenCalled();
  expect(screen.queryByRole("dialog", { name: "保存到网盘" })).toBeNull();

  pendingResolve.resolve(snapshot);
  await screen.findByRole("dialog", { name: "保存到网盘" });
  expect(consumedPending).toHaveBeenCalledTimes(1);
  unmountPending();

  // 3. After re-resolve gives the same share a new handle, a file opened with the old handle is still savable.
  const resolveRefresh = vi.fn()
    .mockResolvedValueOnce(snapshot)
    .mockResolvedValueOnce({
      status: "ok" as const,
      snapshot: {
        handle: "h2",
        titleLabel: "夏日旅行",
        items: [{ id: "shared:h2:a", kind: "file" as const, category: "doc" as const, name: "文件 A", sizeBytes: 1024 }],
      },
    });
  const browseLost = vi.fn().mockRejectedValueOnce({ code: "share_not_found", retry: "none", messageKey: "share.not_found" });
  const refreshPort = sharePort({ resolve: resolveRefresh, browse: browseLost, save });
  const consumedRefresh = vi.fn();
  const { rerender: rerenderRefresh, unmount: unmountRefresh } = render(
    <ExternalSharePage
      shareCode="SHARE-A"
      sessionId="session"
      port={refreshPort}
      listFolders={listFolders}
      saveSharedRequest={null}
      onSaveSharedRequestConsumed={consumedRefresh}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );
  await screen.findByRole("option", { name: /文件 A/ });
  // Trigger handle loss -> re-resolve yields h2.
  fireEvent.click(screen.getByRole("button", { name: "刷新" }));
  await waitFor(() => expect(resolveRefresh).toHaveBeenCalledTimes(2));
  rerenderRefresh(
    <ExternalSharePage
      shareCode="SHARE-A"
      sessionId="session"
      port={refreshPort}
      listFolders={listFolders}
      saveSharedRequest={{ token: 3, entryId: "shared:h1:a" }}
      onSaveSharedRequestConsumed={consumedRefresh}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );
  await screen.findByRole("dialog", { name: "保存到网盘" });
  expect(consumedRefresh).toHaveBeenCalledTimes(1);
  unmountRefresh();

  // 4. If resolving asks for a password or ends in an error, the waiting request is dropped.
  const consumedPasscode = vi.fn();
  const { unmount: unmountPasscode } = render(
    <ExternalSharePage
      shareCode="SHARE-LOCKED"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => ({ status: "passcode_required" as const })), save })}
      listFolders={listFolders}
      saveSharedRequest={{ token: 4, entryId: "shared:h1:a" }}
      onSaveSharedRequestConsumed={consumedPasscode}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );
  await screen.findByLabelText("提取码");
  await waitFor(() => expect(consumedPasscode).toHaveBeenCalledTimes(1));
  expect(screen.queryByRole("dialog", { name: "保存到网盘" })).toBeNull();
  unmountPasscode();

  const consumedError = vi.fn();
  render(
    <ExternalSharePage
      shareCode="SHARE-ERR"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => { throw { code: "network_failed", retry: "manual", messageKey: "share.resolve_failed" }; }), save })}
      listFolders={listFolders}
      saveSharedRequest={{ token: 5, entryId: "shared:h1:a" }}
      onSaveSharedRequestConsumed={consumedError}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );
  await screen.findByText("无法读取该分享，请重试。");
  await waitFor(() => expect(consumedError).toHaveBeenCalledTimes(1));
  expect(screen.queryByRole("dialog", { name: "保存到网盘" })).toBeNull();
});
