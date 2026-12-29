import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFile } from "node:fs/promises";
import { DuplicatesView } from "../../src/features/duplicates/DuplicatesView";
import { useDuplicatesFlow } from "../../src/app/hooks/useDuplicatesFlow";
import { useDuplicateCleanup } from "../../src/features/duplicates/hooks/useDuplicateCleanup";
import { zhCN } from "../../src/locales/zh-CN";
import type { DuplicateEntry, DuplicateGroup, DuplicatesPort } from "../../src/domain/duplicates";

const entry = (id: string, patch: Partial<DuplicateEntry> = {}): DuplicateEntry => ({ id, name: id, parentId: null, parentPath: "", modifiedAt: null, createdAt: "2024-01-01T00:00:00Z", starred: false, inCollections: 0, ...patch });
const group = (items: DuplicateEntry[] = [entry("keep", { starred: true }), entry("remove")]): DuplicateGroup => ({ contentHash: "hash", sizeBytes: 2_000_000, entries: items });
const result = (groups: DuplicateGroup[] = [group()], patch: Partial<Awaited<ReturnType<DuplicatesPort["find"]>>> = {}) => ({ generation: 1, coverage: { files: 10, filesWithHash: 10, building: false }, groups, ...patch });

function port(overrides: Partial<DuplicatesPort> = {}): DuplicatesPort {
  return {
    find: vi.fn(async () => result()),
    verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: true, trashed: false, unverified: false, contentHash: "hash", sizeBytes: 2_000_000,
    }))),
    entryMemberships: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, collectionIds: [] }))),
    listCollectionIds: vi.fn(async () => ["collection"]),
    setMemberships: vi.fn(async () => null),
    moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, name: entryId, outcome: "succeeded" as const,
    }))),
    restore: vi.fn(async ({ entryIds }: { entryIds: string[] }) => ({ status: "restored" as const, results: entryIds.map((entryId) => ({ entryId, outcome: "succeeded" as const })) })),
    reconcileMutation: vi.fn(async () => ({ results: [] })),
    ...overrides,
  };
}

const renderView = (p: DuplicatesPort, props: Partial<React.ComponentProps<typeof DuplicatesView>> = {}) => render(
  <DuplicatesView port={p} drivePort={{} as React.ComponentProps<typeof DuplicatesView>["drivePort"]} sessionId="session" scope={{ kind: "all" }} onBack={vi.fn()} onContentRevision={vi.fn()} {...props} />,
);

describe("duplicate finder UI", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: 1440 });
  });
  it("dup_02_partial_coverage_notice", async () => {
    const p = port({ find: vi.fn(async () => result([], { coverage: { files: 10, filesWithHash: 7, building: false } })) });
    renderView(p); expect(await screen.findByText(/3 个文件尚无指纹/)).toBeVisible();
  });
  it("dup_04_entries_open_view_with_scope", async () => {
    const p = port(); renderView(p, { scope: { kind: "entries", ids: ["a", "b"] } });
    expect(await screen.findByText("所选文件")).toBeVisible();
    expect(p.find).toHaveBeenCalledWith(expect.objectContaining({ scope: { kind: "entries", ids: ["a", "b"] } }));
  });
  it("dup_05_view_renders_groups_and_summary", async () => {
    renderView(port()); expect(await screen.findByRole("heading", { name: "重复文件" })).toBeVisible();
    expect(screen.getByText("共 1 组 · 可释放 1.9 MB")).toBeVisible(); expect(screen.getByText("remove")).toBeVisible();
  });
  it("Q10 全选所有组 names its key, 取消全选 names none", async () => {
    renderView(port({ find: vi.fn(async () => result([group(), { ...group([entry("c"), entry("d")]), contentHash: "other" }])) }));
    fireEvent.click(await screen.findByRole("button", { name: "取消全选" }));
    const all = screen.getByRole("button", { name: "全选所有组" });
    expect(all).toHaveAttribute("aria-keyshortcuts", "Control+A");
    expect(all.title).toContain("Ctrl+A");
    fireEvent.click(all);
    expect(screen.getByRole("button", { name: "取消全选" })).not.toHaveAttribute("aria-keyshortcuts");
  });
  it("dup_05_empty_state", async () => { renderView(port({ find: vi.fn(async () => result([])) })); expect(await screen.findByText("没有找到重复文件")).toBeVisible(); });
  it("dup_06_manual_choice_survives_strategy_change", async () => {
    renderView(port({ find: vi.fn(async () => result([group([entry("a"), entry("b")])])) }));
    const boxes = await screen.findAllByRole("checkbox", { name: /^移到回收站：/ });
    fireEvent.click(boxes[0]!);
    fireEvent.click(screen.getByRole("combobox", { name: "保留策略" }));
    fireEvent.click(await screen.findByRole("option", { name: "最近上传" }));
    expect(boxes[0]).toBeChecked();
    expect(boxes[1]).not.toBeChecked();
    expect(screen.getByText(/已标记 1 个/)).toBeVisible();
  });
  it("dup_10_view_group_box_and_left_out_rows", async () => {
    const entries = [entry("a"), entry("b"), entry("c"), entry("d")];
    renderView(port({ find: vi.fn(async () => result([group(entries)])) }));
    const groupBox = await screen.findByRole("checkbox", { name: "参与清理" });
    const rows = screen.getAllByRole("checkbox", { name: /^移到回收站：/ });
    const cleanGroup = screen.getByRole("button", { name: "仅清理此组" });

    expect(groupBox).toBeChecked();
    expect(rows.map((box) => (box as HTMLInputElement).checked)).toEqual([false, true, true, true]);
    expect(cleanGroup).toBeEnabled();

    fireEvent.click(rows[1]!);
    expect(groupBox).toBePartiallyChecked();
    expect((groupBox as HTMLInputElement).indeterminate).toBe(true);

    fireEvent.click(groupBox);
    await waitFor(() => expect(groupBox).toBeChecked());
    fireEvent.click(groupBox);
    await waitFor(() => expect(groupBox).not.toBeChecked());
    expect(rows.every((box) => !(box as HTMLInputElement).checked)).toBe(true);
    expect(screen.getAllByText("保留")).toHaveLength(4);
    expect(cleanGroup).toBeDisabled();
  });
  it("dup_07_reverify_drops_changed_items", async () => {
    const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, exists: true, trashed: false, unverified: false, contentHash: entryId === "remove" ? "changed" : "hash", sizeBytes: 2_000_000 }))) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    expect(p.moveToTrash).not.toHaveBeenCalled(); expect(hook.current.notice?.failed).toBe(1);
  });
  it("dup_07_memberships_merged_before_trash", async () => {
    const order: string[] = [];
    const p = port({ entryMemberships: vi.fn(async () => { order.push("memberships"); return [{ entryId: "remove", collectionIds: ["collection"] }]; }),
      setMemberships: vi.fn(async () => { order.push("merge"); return null; }), moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => { order.push("trash"); return entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const })); }) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    expect(order).toEqual(["memberships", "merge", "trash"]);
  });
  it("dup_07_uses_trash_never_delete", async () => {
    const p = port(); const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    expect(p.moveToTrash).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["remove"], requestId: expect.any(String) }));
    expect("deletePermanently" in p).toBe(false);
  });
  it("dup_07_undo_restores_from_trash", async () => {
    const p = port(); const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    await act(async () => { await hook.current.undo(); });
    expect(p.restore).toHaveBeenCalledWith(expect.objectContaining({ entryIds: ["remove"], requestId: expect.any(String) }));
  });
  it("dup_07_partial_undo_keeps_unrestored_items_retryable", async () => {
    const p = port({ restore: vi.fn(async () => ({ status: "restored" as const, results: [{ entryId: "remove", outcome: "failed" as const }] })) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    await act(async () => { await hook.current.undo(); });
    expect(hook.current.notice?.succeeded).toEqual(["remove"]);
  });
  it("dup_07_view_refresh_after_cleanup", async () => {
    const p = port(); renderView(p); fireEvent.click(await screen.findByRole("button", { name: "移到回收站" }));
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "移到回收站" }));
    await waitFor(() => expect(p.find).toHaveBeenCalledTimes(2), { timeout: 1_000 });
  });
  it("dup_07_chunks_over_128", async () => {
    const entries = Array.from({ length: 131 }, (_, index) => entry(`row-${index}`, { starred: index === 0 }));
    const p = port(); const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    const ids = entries.slice(1).map(({ id }) => id);
    await act(async () => { await hook.current.cleanup([group(entries)], new Set(["row-0"]), ids); });
    expect(p.moveToTrash).toHaveBeenCalledTimes(2);
    const calls = vi.mocked(p.moveToTrash).mock.calls;
    expect(calls.map(([input]) => input.entryIds.length)).toEqual([128, 2]);
    expect(calls[0]![0].requestId).not.toBe(calls[1]![0].requestId);
  });
  it("dup_08_keepalive_and_return", () => {
    const setActivePage = vi.fn(); const { result: hook } = renderHook(({ page }) => useDuplicatesFlow({ sessionId: "session", port: port(), activePage: page, setActivePage }), { initialProps: { page: "files" as const } });
    act(() => hook.current.open({ kind: "folder", id: "folder", recursive: true }));
    expect(hook.current.scope).toEqual({ kind: "folder", id: "folder", recursive: true });
    act(() => hook.current.back()); expect(setActivePage).toHaveBeenLastCalledWith("files");
  });
  it("dup_08_error_keeps_results", async () => {
    const p = port({ find: vi.fn().mockResolvedValueOnce(result()).mockRejectedValueOnce(new Error("offline")) });
    const view = renderView(p); expect(await screen.findByText("remove")).toBeVisible();
    fireEvent.click(within(screen.getByRole("group", { name: "类型" })).getByRole("button", { name: "图片" }));
    expect(await screen.findByText("查找重复文件失败")).toBeVisible(); expect(screen.getByText("remove")).toBeVisible();
    view.unmount();
  });
  it("dup_09_no_permanent_delete_symbol_used", async () => {
    const source = await readFile("src/features/duplicates/hooks/useDuplicateCleanup.ts", "utf8");
    expect(source).not.toMatch(/deletePermanently|trashDeletePermanently/);
  });
  it("dup_09_trash_only_after_reverify", async () => {
    const events: string[] = []; const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => { events.push("verify"); return entryIds.map((entryId) => ({ entryId, exists: true, trashed: false, unverified: false, contentHash: "hash", sizeBytes: 2_000_000 })); }),
      moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => { events.push("trash"); return entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const })); }) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); }); expect(events).toEqual(["verify", "trash"]);
  });
  it("dup_cleanup_skips_unverified", async () => {
    const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: entryId !== "remove", trashed: false, unverified: entryId === "remove",
      contentHash: entryId === "remove" ? null : "hash", sizeBytes: entryId === "remove" ? null : 2_000_000,
    }))) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    expect(p.moveToTrash).not.toHaveBeenCalled();
    expect(hook.current.notice?.succeeded).toEqual([]);
    expect(hook.current.notice?.skipped).toEqual([{ key: "hash:2000000:keep:remove", id: "remove", name: "remove", unverified: true }]);
  });
  it("dup_cleanup_skips_unverified_even_when_exists_and_hash_match_unverified", async () => {
    const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: true, trashed: false, unverified: entryId === "remove",
      contentHash: "hash", sizeBytes: 2_000_000,
    }))) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    expect(p.moveToTrash).not.toHaveBeenCalled();
    expect(hook.current.notice?.succeeded).toEqual([]);
    expect(hook.current.notice?.skipped).toEqual([{ key: "hash:2000000:keep:remove", id: "remove", name: "remove", unverified: true }]);
  });
  it("dup_cleanup_skips_when_keeper_unverified", async () => {
    const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: true, trashed: false, unverified: entryId === "keep",
      contentHash: "hash", sizeBytes: 2_000_000,
    }))) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup([group()], new Set(["keep"]), ["remove"]); });
    expect(p.moveToTrash).not.toHaveBeenCalled();
    expect(hook.current.notice?.succeeded).toEqual([]);
    expect(hook.current.notice?.skipped).toEqual([{ key: "hash:2000000:keep:remove", id: "remove", name: "remove", unverified: true }]);
  });
  it("dup_cleanup_reports_skipped", async () => {
    const groups = [group(), group([entry("keep2"), entry("remove2")])];
    const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: entryId !== "remove2", trashed: false, unverified: entryId === "remove2",
      contentHash: entryId === "remove2" ? null : "hash", sizeBytes: entryId === "remove2" ? null : 2_000_000,
    }))) });
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", vi.fn()));
    await act(async () => { await hook.current.cleanup(groups, new Set(["keep", "keep2"]), ["remove", "remove2"]); });
    expect(p.moveToTrash).toHaveBeenCalledTimes(1);
    expect(hook.current.notice?.succeeded).toEqual(["remove"]);
    expect(hook.current.notice?.skipped).toEqual([{ key: "hash:2000000:keep2:remove2", id: "remove2", name: "remove2", unverified: true }]);
    expect(zhCN.duplicates.cleanupNotice(1, 1)).toContain("已移到回收站 1 个");
    expect(zhCN.duplicates.cleanupNotice(1, 1)).toContain("1 个无法确认已跳过");
  });
  it("dup_cleanup_partial_trash_failure_keeps_succeeded_and_reloads", async () => {
    const removes = Array.from({ length: 129 }, (_, index) => entry(`remove-${index}`));
    const entries = [entry("keep", { starred: true }), ...removes];
    const markedIds = removes.map(({ id }) => id);
    let trashCalls = 0;
    const p = port({
      verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
        entryId, exists: true, trashed: false, unverified: false, contentHash: "hash", sizeBytes: 2_000_000,
      }))),
      moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => {
        trashCalls += 1;
        if (trashCalls === 2) throw new Error("network");
        return entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const }));
      }),
    });
    const onFinished = vi.fn();
    const { result: hook } = renderHook(() => useDuplicateCleanup(p, "session", onFinished));
    await act(async () => { await hook.current.cleanup([group(entries)], new Set(["keep"]), markedIds); });
    const notice = hook.current.notice!;
    expect(onFinished).toHaveBeenCalledTimes(1);
    expect(notice.succeeded).toHaveLength(128);
    expect(notice.succeeded).toContain("remove-0");
    expect(notice.skipped).toEqual([{ key: "hash:2000000:keep:remove-128", id: "remove-128", name: "remove-128", unverified: true }]);
    expect(notice.retryIds).toEqual(["remove-128"]);
    expect(notice.skipped.some((file) => notice.succeeded.includes(file.id))).toBe(false);
    await act(async () => { await hook.current.undo(); });
    expect(p.restore).toHaveBeenCalledWith(expect.objectContaining({ entryIds: notice.succeeded }));
    const restoreCalls = vi.mocked(p.restore).mock.calls;
    expect(restoreCalls[0]![0].entryIds).not.toContain("remove-128");
  });
  it("dup_05_skipped_notice_uses_shared_button_and_lists_names", async () => {
    const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: true, trashed: false, unverified: entryId === "remove", contentHash: "hash", sizeBytes: 2_000_000,
    }))) });
    renderView(p);
    fireEvent.click(await screen.findByRole("button", { name: "移到回收站" }));
    await act(async () => {
      fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "移到回收站" }));
    });
    const toggle = await screen.findByRole("button", { name: "查看跳过的文件（1）" });
    expect(toggle).toHaveClass("mp-btn", "mp-btn--ghost", "mp-btn--sm");
    expect(screen.queryByRole("list", { name: "已跳过的文件" })).toBeNull();
    fireEvent.click(toggle);
    const list = screen.getByRole("list", { name: "已跳过的文件" });
    expect(within(list).getByText("remove")).toBeVisible();
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(toggle).toHaveAttribute("aria-controls", list.id);
  });
  it("dup_05_mixed_cleanup_reports_skipped_names_counts_and_retry", async () => {
    const groups = [
      { ...group([entry("keep-ok", { starred: true }), entry("remove-ok")]), contentHash: "hash-ok" },
      { ...group([entry("keep-unv", { starred: true }), entry("remove-unv")]), contentHash: "hash-unv" },
      { ...group([entry("keep-changed", { starred: true }), entry("remove-changed")]), contentHash: "hash-changed" },
      { ...group([entry("keep-fail", { starred: true }), entry("remove-fail")]), contentHash: "hash-fail" },
    ];
    const hashFor = (entryId: string) => entryId.endsWith("ok") ? "hash-ok"
      : entryId.endsWith("unv") ? "hash-unv"
      : entryId.endsWith("changed") ? "changed"
      : "hash-fail";
    const p = port({
      find: vi.fn(async () => result(groups)),
      verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
        entryId,
        exists: true,
        trashed: false,
        unverified: entryId === "remove-unv" || entryId === "keep-unv",
        contentHash: hashFor(entryId),
        sizeBytes: 2_000_000,
      }))),
      moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
        entryId, name: entryId, outcome: entryId === "remove-fail" ? "failed" as const : "succeeded" as const,
      }))),
    });
    renderView(p);
    fireEvent.click(await screen.findByRole("button", { name: "移到回收站" }));
    await act(async () => {
      fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "移到回收站" }));
    });
    const notice = await screen.findByText(/已移到回收站 1 个/);
    expect(notice).toHaveTextContent("已移到回收站 1 个，1 个无法确认已跳过，1 个已跳过，失败 1 个。");
    const toggle = screen.getByRole("button", { name: "查看跳过的文件（2）" });
    fireEvent.click(toggle);
    const list = screen.getByRole("list", { name: "已跳过的文件" });
    expect(within(list).getByText("remove-unv")).toBeVisible();
    expect(within(list).getByText("remove-changed")).toBeVisible();
    expect(within(list).queryByText("remove-ok")).toBeNull();
    expect(within(list).queryByText("remove-fail")).toBeNull();
    expect(screen.getByRole("button", { name: "重试失败项" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "撤销" })).toBeEnabled();
  });
  it("dup_05_skipped_list_toggle_a11y_and_state_reset", async () => {
    const p = port({ verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: true, trashed: false, unverified: entryId === "remove", contentHash: "hash", sizeBytes: 2_000_000,
    }))) });
    renderView(p);
    fireEvent.click(await screen.findByRole("button", { name: "移到回收站" }));
    await act(async () => {
      fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "移到回收站" }));
    });
    const toggle = await screen.findByRole("button", { name: "查看跳过的文件（1）" });
    fireEvent.click(toggle);
    const list = screen.getByRole("list", { name: "已跳过的文件" });
    expect(toggle).toHaveAttribute("aria-controls", list.id);
    expect(list).toHaveAttribute("id", list.id);
    fireEvent.click(screen.getByRole("button", { name: "重试失败项" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "查看跳过的文件（1）" })).toHaveAttribute("aria-expanded", "false"));
    expect(screen.queryByRole("list", { name: "已跳过的文件" })).toBeNull();
  });
});

function stubCompactViewport(compact: boolean) {
  const originalWidth = window.innerWidth;
  const originalMatchMedia = window.matchMedia;
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: compact, media: query, onchange: null,
    addEventListener: vi.fn(), removeEventListener: vi.fn(),
    addListener: vi.fn(), removeListener: vi.fn(), dispatchEvent: vi.fn(),
  }));
  Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: compact ? 980 : 1440 });
  return () => {
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: originalWidth });
    window.matchMedia = originalMatchMedia;
    vi.unstubAllGlobals();
  };
}

describe("duplicates FB-18 compact filters and W1D-R5 row action", () => {
  it("fb18_compact_moves_min_size_and_strategy_into_one_filter_menu", async () => {
    const restore = stubCompactViewport(true);
    try {
      const p = port();
      renderView(p);
      await screen.findByText("remove");
      expect(document.querySelector(".mp-duplicates-filters .mp-select-trigger")).toBeNull();
      expect(document.querySelector(".mp-duplicates-select-field")).toBeNull();
      const trigger = screen.getByRole("button", { name: "重复文件筛选" });
      expect(trigger).toHaveAttribute("aria-haspopup", "menu");
      fireEvent.click(trigger);
      const menu = await screen.findByRole("menu", { name: "重复文件筛选" });
      expect(within(menu).getByText("最小大小")).toBeVisible();
      expect(within(menu).getByText("保留策略")).toBeVisible();
      expect(within(menu).getByRole("menuitemradio", { name: "最早上传" })).toHaveAttribute("aria-checked", "true");
      expect(within(menu).getByRole("menuitemradio", { name: "1 MB" })).toHaveAttribute("aria-checked", "true");

      fireEvent.click(within(menu).getByRole("menuitemradio", { name: "最近上传" }));
      await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
      fireEvent.click(screen.getByRole("button", { name: "重复文件筛选" }));
      const reopened = await screen.findByRole("menu", { name: "重复文件筛选" });
      expect(within(reopened).getByRole("menuitemradio", { name: "最近上传" })).toHaveAttribute("aria-checked", "true");

      fireEvent.click(within(reopened).getByRole("menuitemradio", { name: "100 MB" }));
      await waitFor(() => expect(p.find).toHaveBeenLastCalledWith(expect.objectContaining({ minSizeBytes: 104_857_600 })));
    } finally {
      restore();
    }
  });

  it("fb18_wide_keeps_selects_in_the_filter_row", async () => {
    const restore = stubCompactViewport(false);
    try {
      renderView(port());
      await screen.findByText("remove");
      expect(document.querySelectorAll(".mp-duplicates-filters .mp-select-trigger")).toHaveLength(2);
      expect(document.querySelector(".mp-duplicates-filter-trigger")).toBeNull();
    } finally {
      restore();
    }
  });

  it("w1d_r5_compact_row_uses_shared_icon_button_for_open_folder", async () => {
    const restore = stubCompactViewport(true);
    try {
      const onOpenFolder = vi.fn();
      const withParents = group([
        entry("keep", { starred: true, parentId: "folder-1", parentPath: "旅行照片" }),
        entry("remove", { parentId: "folder-1", parentPath: "旅行照片" }),
      ]);
      renderView(port({ find: vi.fn(async () => result([withParents])) }), { onOpenFolder });
      await screen.findByText("remove");
      expect(document.querySelector(".mp-duplicate-row button.mp-duplicate-open.mp-btn")).toBeNull();
      const openButtons = screen.getAllByRole("button", { name: "打开所在文件夹" });
      expect(openButtons.length).toBeGreaterThan(0);
      expect(openButtons[0]).toHaveClass("mp-icon-button", "mp-icon-button--sm", "mp-duplicate-open");
      expect(document.querySelector(".mp-duplicate-meta-sep")).toBeInTheDocument();
      fireEvent.click(openButtons[0]!);
      expect(onOpenFolder).toHaveBeenCalledWith(expect.objectContaining({ id: "keep", parentId: "folder-1" }));
    } finally {
      restore();
    }
  });
});
