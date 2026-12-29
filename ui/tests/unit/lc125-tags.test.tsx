import { useRef, useState } from "react";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion } from "../../src/components/feedback";
import { LibraryDialogs, type LibraryDialogsHandle } from "../../src/features/library/components/LibraryDialogs";
import { BatchTagDialog } from "../../src/features/library/components/TagDialogs";
import { useEntities } from "../../src/features/library/hooks/useEntities";
import type { LibraryEntity, LibraryPort, LibraryTagRenameResult, LibraryTagsEditResult } from "../../src/domain/library";
import { zhCN } from "../../src/locales/zh-CN";
import { expectStepsAside } from "./helpers/stepsAside";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const tagA: LibraryEntity = { entityId: 1, kind: "tag", name: "动作", count: 3, avatarEntryId: null, recentFolderIds: [] };
const tagB: LibraryEntity = { entityId: 2, kind: "tag", name: "剧情", count: 5, avatarEntryId: null, recentFolderIds: [] };

function DialogsHarness({
  port,
  initialTags = [tagA, tagB],
  onApi,
}: {
  port: LibraryPort;
  initialTags?: LibraryEntity[];
  onApi?: (api: { ref: React.RefObject<LibraryDialogsHandle | null>; getTags: () => LibraryEntity[] }) => void;
}) {
  const ref = useRef<LibraryDialogsHandle | null>(null);
  const [tags, setTags] = useState<LibraryEntity[]>(initialTags);
  onApi?.({ ref, getTags: () => tags });
  return (
    <FeedbackProvider>
      <FeedbackRegion id="app" />
      <button type="button" onClick={(e) => ref.current?.openRenameTag(tagA, e.currentTarget)}>open-rename</button>
      <button type="button" onClick={(e) => ref.current?.openDeleteTag(tagA, e.currentTarget)}>open-delete</button>
      <LibraryDialogs
        ref={ref}
        sessionId="s1"
        accountKey="a1"
        listDirectory={vi.fn()}
        libraryPort={port}
        rootsDialogOpen={false}
        onCloseRootsDialog={vi.fn()}
        onConfirmRootsDialog={vi.fn()}
        manageOpen={false}
        roots={[]}
        rootLocations={{}}
        workCounts={{}}
        onCloseManage={vi.fn()}
        onRemoveRoot={vi.fn()}
        onImportFromManage={vi.fn()}
        onRenameTagSaved={vi.fn()}
        onDeleteTagSaved={vi.fn()}
        onOptimisticRenameTag={(id, name) => setTags((prev) => prev.map((t) => (t.entityId === id ? { ...t, name } : t)))}
        onRollbackRenameTag={(id, _attempted, oldName) => setTags((prev) => prev.map((t) => (t.entityId === id ? { ...t, name: oldName } : t)))}
        onOptimisticDeleteTag={(id) => setTags((prev) => prev.filter((t) => t.entityId !== id))}
        onRollbackDeleteTag={(tag) => setTags((prev) => (prev.some((t) => t.entityId === tag.entityId) ? prev : [...prev, tag]))}
        knownTags={tags}
        batchWorks={[]}
        tagOptions={[]}
        onBatchSaved={vi.fn()}
      />
    </FeedbackProvider>
  );
}

describe("LC-125 R4 tags step aside", () => {
  it("lc125_tag_rename_steps_aside", async () => {
    const def = deferred<LibraryTagRenameResult>();
    const tagRename = vi.fn().mockReturnValue(def.promise);
    const port = { tagRename, tagDelete: vi.fn() } as unknown as LibraryPort;
    let getTags!: () => LibraryEntity[];

    render(<DialogsHarness port={port} onApi={(api) => { getTags = api.getTags; }} />);

    fireEvent.click(screen.getByText("open-rename"));
    const input = await screen.findByLabelText(zhCN.library.metadata.renameLabel);
    fireEvent.change(input, { target: { value: "新动作" } });
    const confirmBtn = screen.getByRole("button", { name: zhCN.library.metadata.renameTitle });

    await expectStepsAside({
      confirm: () => {
        fireEvent.click(confirmBtn);
        fireEvent.click(confirmBtn);
      },
      expectSteppedAside: () => {
        expect(tagRename).toHaveBeenCalledTimes(1);
        expect(getTags().find((t) => t.entityId === 1)?.name).toBe("新动作");
      },
      fail: () => def.reject({ code: "rate_limited", messageKey: "ipc.rate_limited" }),
      expectAfterFailure: () => {
        expect(getTags().find((t) => t.entityId === 1)?.name).toBe("动作");
        expect(screen.getByText(zhCN.shell.app.view)).toBeTruthy();
      },
    });

    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    expect(await screen.findByLabelText(zhCN.library.metadata.renameLabel)).toHaveValue("新动作");
    expect(screen.getByText("操作过于频繁，请稍后再试。")).toBeVisible();
  });

  it("lc125_tag_rename_merge_known_and_remote", async () => {
    const def = deferred<LibraryTagRenameResult>();
    const tagRename = vi.fn().mockReturnValue(def.promise);
    const port = { tagRename, tagDelete: vi.fn() } as unknown as LibraryPort;

    render(<DialogsHarness port={port} initialTags={[tagA, tagB]} />);

    // Known target in the list: merge question appears before closing.
    fireEvent.click(screen.getByText("open-rename"));
    fireEvent.change(await screen.findByLabelText(zhCN.library.metadata.renameLabel), { target: { value: "剧情" } });
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.renameTitle }));
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.getByText(zhCN.library.metadata.mergeBody("动作", "剧情", 5))).toBeVisible();
    expect(tagRename).not.toHaveBeenCalled();

    // Unknown target on page, remote answers mergeRequired -> lasting notice + 查看.
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.scrape.cancel }));
    fireEvent.click(screen.getByText("open-rename"));
    fireEvent.change(await screen.findByLabelText(zhCN.library.metadata.renameLabel), { target: { value: "远程同名" } });
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.renameTitle }));
    expect(screen.queryByRole("dialog")).toBeNull();

    await act(async () => {
      def.resolve({
        affectedWorks: 0,
        opIds: ["op-1"],
        mergeRequired: { targetEntityId: 99, targetName: "远程同名", targetWorkCount: 2 },
      });
    });

    await waitFor(() => expect(screen.getByText(zhCN.library.metadata.mergePendingNamedNotice("远程同名"))).toBeTruthy());
    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    expect(await screen.findByText(zhCN.library.metadata.mergeBody("动作", "远程同名", 2))).toBeVisible();
  });

  it("lc125_tag_delete_steps_aside", async () => {
    const def = deferred<{ affectedWorks: number }>();
    const tagDelete = vi.fn().mockReturnValue(def.promise);
    const port = { tagRename: vi.fn(), tagDelete } as unknown as LibraryPort;
    let getTags!: () => LibraryEntity[];

    render(<DialogsHarness port={port} onApi={(api) => { getTags = api.getTags; }} />);

    fireEvent.click(screen.getByText("open-delete"));
    const confirmBtn = await screen.findByRole("button", { name: zhCN.library.metadata.deleteConfirm });

    await expectStepsAside({
      confirm: () => {
        fireEvent.click(confirmBtn);
        fireEvent.click(confirmBtn);
      },
      expectSteppedAside: () => {
        expect(tagDelete).toHaveBeenCalledTimes(1);
        expect(getTags().find((t) => t.entityId === 1)).toBeUndefined();
      },
      fail: () => def.reject({ code: "rate_limited", messageKey: "ipc.rate_limited" }),
      expectAfterFailure: () => {
        expect(getTags().find((t) => t.entityId === 1)?.name).toBe("动作");
        expect(screen.getByText(zhCN.shell.app.view)).toBeTruthy();
      },
    });

    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    expect(await screen.findByRole("button", { name: zhCN.library.metadata.deleteConfirm })).toBeVisible();
    expect(screen.getByText("操作过于频繁，请稍后再试。")).toBeVisible();
  });

  it("lc125_batch_tag_three_quick_edits_second_fails", async () => {
    const d1 = deferred<LibraryTagsEditResult>();
    const d2 = deferred<LibraryTagsEditResult>();
    const d3 = deferred<LibraryTagsEditResult>();
    const tagsEdit = vi.fn()
      .mockReturnValueOnce(d1.promise)
      .mockReturnValueOnce(d2.promise)
      .mockReturnValueOnce(d3.promise);
    const port = {
      workDetails: vi.fn().mockResolvedValue([{ folderId: "w1", tags: [] }]),
      tagsEdit,
    } as unknown as Pick<LibraryPort, "workDetails" | "tagsEdit">;

    render(
      <BatchTagDialog
        open
        works={[{ folderId: "w1", name: "作品一" }]}
        port={port}
        sessionId="s1"
        tagOptions={[]}
        originElement={null}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );

    const input = await screen.findByLabelText(zhCN.library.metadata.placeholder);
    const addBtn = screen.getByRole("button", { name: zhCN.library.metadata.batchAdd });

    fireEvent.change(input, { target: { value: "甲" } });
    fireEvent.click(addBtn);
    fireEvent.change(input, { target: { value: "乙" } });
    fireEvent.click(addBtn);
    fireEvent.change(input, { target: { value: "丙" } });
    fireEvent.click(addBtn);

    // Input and remove buttons are never locked while queued.
    expect(input).not.toBeDisabled();
    expect(screen.getByRole("button", { name: zhCN.library.metadata.batchRemove("丙") })).not.toBeDisabled();
    // Serialized queue: only edit 1 is in flight.
    expect(tagsEdit).toHaveBeenCalledTimes(1);

    await act(async () => {
      d1.resolve({ tags: [{ entityId: 101, name: "甲", workCount: 1 }], opIds: ["op-1"] });
    });
    await waitFor(() => expect(tagsEdit).toHaveBeenCalledTimes(2));
    // Coverage keeps waiting edits (乙 and 丙) after edit 1 settles.
    expect(screen.getByText("甲")).toBeVisible();
    expect(screen.getByText("乙")).toBeVisible();
    expect(screen.getByText("丙")).toBeVisible();

    await act(async () => {
      d2.reject(new Error("second failed"));
    });
    await waitFor(() => expect(tagsEdit).toHaveBeenCalledTimes(3));
    // Only 乙 is rolled back; 甲 and 丙 remain.
    expect(screen.getByText("甲")).toBeVisible();
    expect(screen.queryByText("乙")).toBeNull();
    expect(screen.getByText("丙")).toBeVisible();

    await act(async () => {
      d3.resolve({
        tags: [
          { entityId: 101, name: "甲", workCount: 1 },
          { entityId: 103, name: "丙", workCount: 1 },
        ],
        opIds: ["op-3"],
      });
    });
    expect(screen.getByText("甲")).toBeVisible();
    expect(screen.queryByText("乙")).toBeNull();
    expect(screen.getByText("丙")).toBeVisible();
  });

  it("lc125_batch_tag_remove_just_added_never_sends_fake_id", async () => {
    const d1 = deferred<LibraryTagsEditResult>();
    const tagsEdit = vi.fn()
      .mockReturnValueOnce(d1.promise)
      .mockResolvedValueOnce({ tags: [], opIds: ["op-2"] });
    const port = {
      workDetails: vi.fn().mockResolvedValue([{ folderId: "w1", tags: [] }]),
      tagsEdit,
    } as unknown as Pick<LibraryPort, "workDetails" | "tagsEdit">;

    render(
      <BatchTagDialog
        open
        works={[{ folderId: "w1", name: "作品一" }]}
        port={port}
        sessionId="s1"
        tagOptions={[]}
        originElement={null}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />,
    );

    const input = await screen.findByLabelText(zhCN.library.metadata.placeholder);
    const addBtn = screen.getByRole("button", { name: zhCN.library.metadata.batchAdd });

    // Add A (in flight) and B (queued), then remove both immediately.
    fireEvent.change(input, { target: { value: "标签A" } });
    fireEvent.click(addBtn);
    fireEvent.change(input, { target: { value: "标签B" } });
    fireEvent.click(addBtn);

    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.batchRemove("标签B") }));
    expect(screen.queryByText("标签B")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.batchRemove("标签A") }));

    await act(async () => {
      d1.resolve({ tags: [{ entityId: 500, name: "标签A", workCount: 1 }], opIds: ["op-1"] });
    });

    await waitFor(() => expect(tagsEdit).toHaveBeenCalledTimes(2));
    // Never sends a fake negative id; removes标签A by its real id 500; B was cancelled from queue.
    expect(tagsEdit.mock.calls[1]?.[0].remove).toEqual([500]);
  });

  it("lc125_batch_tag_keeps_waiting_edits_when_the_list_behind_is_read_again", async () => {
    const tagsEdit = vi.fn(() => new Promise<LibraryTagsEditResult>(() => undefined));
    const workDetails = vi.fn(async () => [{ folderId: "w1", tags: [] }]);
    const port = { workDetails, tagsEdit } as unknown as Pick<LibraryPort, "workDetails" | "tagsEdit">;
    const view = () => (
      <FeedbackProvider>
        <BatchTagDialog open works={[{ folderId: "w1", name: "作品" }]} port={port} sessionId="s1"
          tagOptions={[]} originElement={null} onClose={vi.fn()} onSaved={vi.fn()} />
      </FeedbackProvider>
    );
    const { rerender } = render(view());
    fireEvent.change(await screen.findByLabelText(zhCN.library.metadata.placeholder), { target: { value: "等待中" } });
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.batchAdd }));
    expect(screen.getByText("等待中")).toBeInTheDocument();
    rerender(view());
    expect(screen.getByText("等待中")).toBeInTheDocument();
    expect(workDetails).toHaveBeenCalledTimes(1);
  });

  it("lc125_ft1_batch_tag_closed_keeps_old_works_and_isolates_reopen", async () => {
    const deferreds = new Map<string, ReturnType<typeof deferred<LibraryTagsEditResult>>>();
    const tagsEdit = vi.fn().mockImplementation((input: { add?: string[] }) => {
      const name = input.add?.[0] ?? "";
      const def = deferred<LibraryTagsEditResult>();
      deferreds.set(name, def);
      return def.promise;
    });
    const port = {
      workDetails: vi.fn().mockImplementation(async (input: { folderIds: string[] }) =>
        input.folderIds.map((folderId) => ({ folderId, tags: [] })),
      ),
      tagsEdit,
    } as unknown as Pick<LibraryPort, "workDetails" | "tagsEdit">;

    const { rerender } = render(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <BatchTagDialog
          open
          works={[{ folderId: "old-1", name: "旧作品" }]}
          port={port}
          sessionId="s1"
          tagOptions={[]}
          originElement={null}
          onClose={vi.fn()}
          onSaved={vi.fn()}
        />
      </FeedbackProvider>,
    );

    const input = await screen.findByLabelText(zhCN.library.metadata.placeholder);
    const addBtn = screen.getByRole("button", { name: zhCN.library.metadata.batchAdd });
    fireEvent.change(input, { target: { value: "旧一" } });
    fireEvent.click(addBtn);
    fireEvent.change(input, { target: { value: "旧二" } });
    fireEvent.click(addBtn);
    expect(tagsEdit).toHaveBeenCalledTimes(1);
    expect(tagsEdit.mock.calls[0]?.[0].folderIds).toEqual(["old-1"]);

    // Close dialog and open for other works while old queue is still running.
    rerender(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <BatchTagDialog
          open={false}
          works={[{ folderId: "new-1", name: "新作品" }]}
          port={port}
          sessionId="s1"
          tagOptions={[]}
          originElement={null}
          onClose={vi.fn()}
          onSaved={vi.fn()}
        />
      </FeedbackProvider>,
    );

    rerender(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <BatchTagDialog
          open
          works={[{ folderId: "new-1", name: "新作品" }]}
          port={port}
          sessionId="s1"
          tagOptions={[]}
          originElement={null}
          onClose={vi.fn()}
          onSaved={vi.fn()}
        />
      </FeedbackProvider>,
    );

    const newInput = await screen.findByLabelText(zhCN.library.metadata.placeholder);
    fireEvent.change(newInput, { target: { value: "新标签" } });
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.batchAdd }));

    await act(async () => {
      deferreds.get("旧一")!.resolve({ tags: [{ entityId: 11, name: "旧一", workCount: 1 }], opIds: ["op-1"] });
    });

    await waitFor(() => expect(tagsEdit.mock.calls.some((call) => call[0].add?.[0] === "旧二")).toBe(true));
    const oldTwoCall = tagsEdit.mock.calls.find((call) => call[0].add?.[0] === "旧二");
    expect(oldTwoCall?.[0].folderIds).toEqual(["old-1"]);
    // Old session's coverage must NOT overwrite the newly opened dialog.
    expect(screen.queryByText("旧一")).toBeNull();
    expect(screen.getByText("新标签")).toBeVisible();

    // Failure of the closed session's second edit is published to app region with tag name.
    await act(async () => {
      deferreds.get("旧二")!.reject({ code: "rate_limited", messageKey: "ipc.rate_limited" });
    });
    await waitFor(() => expect(screen.getByText(/旧二/)).toBeVisible());
    expect(screen.getByText(/操作过于频繁/)).toBeVisible();
  });

  it("lc125_ft2_remove_inflight_add_hides_immediately_and_readd_wins", async () => {
    const d1 = deferred<LibraryTagsEditResult>();
    const tagsEdit = vi.fn().mockReturnValueOnce(d1.promise).mockResolvedValue({ tags: [], opIds: ["op-2"] });
    const port = {
      workDetails: vi.fn().mockResolvedValue([{ folderId: "w1", tags: [] }]),
      tagsEdit,
    } as unknown as Pick<LibraryPort, "workDetails" | "tagsEdit">;

    render(
      <FeedbackProvider>
        <FeedbackRegion id="app" />
        <BatchTagDialog
          open
          works={[{ folderId: "w1", name: "作品一" }]}
          port={port}
          sessionId="s1"
          tagOptions={[]}
          originElement={null}
          onClose={vi.fn()}
          onSaved={vi.fn()}
        />
      </FeedbackProvider>,
    );

    const input = await screen.findByLabelText(zhCN.library.metadata.placeholder);
    const addBtn = screen.getByRole("button", { name: zhCN.library.metadata.batchAdd });
    fireEvent.change(input, { target: { value: "瞬时标签" } });
    fireEvent.click(addBtn);
    expect(screen.getByText("瞬时标签")).toBeVisible();

    // Remove while the add is in flight: must disappear in the same frame!
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.batchRemove("瞬时标签") }));
    expect(screen.queryByText("瞬时标签")).toBeNull();

    // When the failed add settles after being removed, nothing is sent and no error is shown.
    await act(async () => {
      d1.reject({ code: "rate_limited", messageKey: "ipc.rate_limited" });
    });
    expect(tagsEdit).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/操作过于频繁/)).toBeNull();

    // Add again while another add is in flight, remove, then re-add: tag stays at the end.
    const d2 = deferred<LibraryTagsEditResult>();
    const d3 = deferred<LibraryTagsEditResult>();
    tagsEdit.mockReturnValueOnce(d2.promise).mockReturnValueOnce(d3.promise);
    fireEvent.change(input, { target: { value: "回加标签" } });
    fireEvent.click(addBtn);
    fireEvent.click(screen.getByRole("button", { name: zhCN.library.metadata.batchRemove("回加标签") }));
    expect(screen.queryByText("回加标签")).toBeNull();
    fireEvent.change(input, { target: { value: "回加标签" } });
    fireEvent.click(addBtn);
    expect(screen.getByText("回加标签")).toBeVisible();

    await act(async () => {
      d2.resolve({ tags: [{ entityId: 77, name: "回加标签", workCount: 1 }], opIds: ["op-2"] });
    });
    await act(async () => {
      d3.resolve({ tags: [{ entityId: 77, name: "回加标签", workCount: 1 }], opIds: ["op-3"] });
    });
    expect(screen.getByText("回加标签")).toBeVisible();
  });

  it("lc125_ft6_useEntities_restore_position_total_and_rename_order", async () => {
    const port = {
      entitiesPage: vi.fn().mockResolvedValue({
        items: [
          { entityId: 1, kind: "tag", name: "一", count: 3, avatarEntryId: null, recentFolderIds: [] },
          { entityId: 2, kind: "tag", name: "二", count: 2, avatarEntryId: null, recentFolderIds: [] },
          { entityId: 3, kind: "tag", name: "三", count: 1, avatarEntryId: null, recentFolderIds: [] },
        ],
        total: 3,
        nextCursor: null,
      }),
    } as unknown as LibraryPort;

    const { result } = renderHook(() => useEntities(port, "s1", "tag"));
    await waitFor(() => expect(result.current.items).toHaveLength(3));

    const removed = result.current.items[1]!;
    act(() => result.current.removeLocal(2));
    expect(result.current.items.map((x) => x.entityId)).toEqual([1, 3]);
    expect(result.current.total).toBe(2);

    // Removing a missing id does not decrement total.
    act(() => result.current.removeLocal(999));
    expect(result.current.total).toBe(2);

    // Restore puts it back at its old index (1), not at the end.
    act(() => result.current.restoreLocal(removed));
    expect(result.current.items.map((x) => x.entityId)).toEqual([1, 2, 3]);
    expect(result.current.total).toBe(3);

    // Restoring an already-present tag does not increment total.
    act(() => result.current.restoreLocal(removed));
    expect(result.current.total).toBe(3);

    // Two quick renames of one tag: failure of the first does not overwrite the second.
    act(() => result.current.renameLocal(1, "第一次改名"));
    act(() => result.current.renameLocal(1, "第二次改名"));
    act(() => result.current.rollbackRenameLocal?.(1, "第一次改名", "一"));
    expect(result.current.items.find((x) => x.entityId === 1)?.name).toBe("第二次改名");
  });
});
