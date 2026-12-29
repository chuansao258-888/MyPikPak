import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { KeepRulesDialog } from "../../src/features/duplicates/components/KeepRulesDialog";
import { useDuplicates } from "../../src/features/duplicates/hooks/useDuplicates";
import { DuplicatesView } from "../../src/features/duplicates/DuplicatesView";
import { BatchRenameDialog } from "../../src/features/batch-rename";
import type {
  BatchRenameController,
  BatchRenameOpenRequest,
} from "../../src/domain/batchRename";
import type {
  DuplicateEntry,
  DuplicateFolder,
  DuplicateGroup,
  DuplicatesPort,
} from "../../src/domain/duplicates";
import { defaultKeepRules, type KeepRule } from "../../src/domain/keepRules";
import { zhCN } from "../../src/locales/zh-CN";

const entry = (id: string, patch: Partial<DuplicateEntry> = {}): DuplicateEntry => ({
  id,
  parentId: null,
  name: `${id}.mp4`,
  parentPath: "",
  modifiedAt: null,
  createdAt: "2024-01-01T00:00:00Z",
  starred: false,
  inCollections: 0,
  ...patch,
});

const folder = (id: string, patch: Partial<DuplicateFolder> = {}): DuplicateFolder => ({
  id,
  parentId: null,
  isWork: false,
  singleFile: false,
  ...patch,
});

const group = (entries: DuplicateEntry[], hash = "hash"): DuplicateGroup => ({
  contentHash: hash,
  sizeBytes: 2_000_000,
  entries,
});

function port({
  rules = defaultKeepRules(),
  groups = [group([entry("keep"), entry("remove")])],
  folders = [],
  setKeepRules,
}: {
  rules?: KeepRule[];
  groups?: DuplicateGroup[];
  folders?: DuplicateFolder[];
  setKeepRules?: DuplicatesPort["setKeepRules"];
} = {}): DuplicatesPort {
  return {
    find: vi.fn(async () => ({
      generation: 1,
      coverage: { files: 10, filesWithHash: 10, building: false },
      groups,
      folders,
    })),
    verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: true, trashed: false, unverified: false, contentHash: "hash", sizeBytes: 2_000_000,
    }))),
    keepRules: vi.fn(async () => rules.map((rule) => ({ ...rule, ...(rule.folder ? { folder: { ...rule.folder } } : {}) }))),
    setKeepRules: setKeepRules ?? vi.fn(async ({ rules: next }) => next),
    entryMemberships: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, collectionIds: [] }))),
    listCollectionIds: vi.fn(async () => []),
    setMemberships: vi.fn(async () => null),
    moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const }))),
    restore: vi.fn(async ({ entryIds }: { entryIds: string[] }) => ({
      status: "restored" as const,
      results: entryIds.map((entryId) => ({ entryId, outcome: "succeeded" as const })),
    })),
    reconcileMutation: vi.fn(async () => ({ results: [] })),
  };
}

function renderView(
  duplicates: DuplicatesPort,
  drivePort: React.ComponentProps<typeof DuplicatesView>["drivePort"] = {} as React.ComponentProps<typeof DuplicatesView>["drivePort"],
) {
  return render(
    <DuplicatesView
      port={duplicates}
      drivePort={drivePort}
      sessionId="session"
      scope={{ kind: "all" }}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
  );
}

async function openRules() {
  fireEvent.click(await screen.findByRole("button", { name: /^\d+ 条$/ }));
  return screen.findByRole("dialog", { name: zhCN.duplicates.keepRulesTitle });
}

function ruleRows(dialog: HTMLElement) {
  return [...dialog.querySelectorAll<HTMLElement>(".mp-ordered-rule")];
}

describe("LC-110 keep rules UI", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: 1440 });
  });

  it("lc110_a_refresh_leaves_the_open_draft_alone", () => {
    const rules = defaultKeepRules();
    const props = { rules, sessionId: "session", onCancel: vi.fn(), onSave: vi.fn() };
    const view = render(<KeepRulesDialog {...props} open />);
    const dialog = screen.getByRole("dialog");
    fireEvent.click(within(ruleRows(dialog)[0]!).getByRole("button", { name: zhCN.duplicates.removeRule }));
    view.rerender(<KeepRulesDialog {...props} rules={[...rules]} open />);
    expect(ruleRows(dialog)).toHaveLength(rules.length - 1);
    view.rerender(<KeepRulesDialog {...props} open={false} />);
    view.rerender(<KeepRulesDialog {...props} open />);
    expect(ruleRows(screen.getByRole("dialog"))).toHaveLength(rules.length);
  });

  it("lc110_the_menu_of_the_dialog_stands_above_it", async () => {
    render(<KeepRulesDialog open rules={defaultKeepRules()} sessionId="session" onCancel={vi.fn()} onSave={vi.fn()} />);
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: zhCN.duplicates.addRule }));
    // menu.css lifts a menu with this mark over the dialog; the browser spec clicks an entry.
    expect(await screen.findByRole("menu")).toHaveAttribute("data-over-dialog", "true");
  });

  it("lc110_a_second_press_moves_the_same_rule", () => {
    render(<KeepRulesDialog open rules={defaultKeepRules()} sessionId="session" onCancel={vi.fn()} onSave={vi.fn()} />);
    const dialog = screen.getByRole("dialog");
    const button = within(ruleRows(dialog)[2]!).getByRole("button", { name: zhCN.duplicates.moveRuleUp });
    button.focus();
    fireEvent.click(button);
    expect(button).toHaveFocus();
    fireEvent.click(button);
    expect(ruleRows(dialog)[0]).toHaveTextContent(zhCN.duplicates.ruleDeleteSingle);
  });

  it("lc110_a_slow_answer_does_not_bring_back_old_rules", async () => {
    const p = port({ rules: [{ kind: "deleteRoot" }] });
    let finish!: (value: Awaited<ReturnType<DuplicatesPort["find"]>>) => void;
    const originalFind = p.find;
    const answer = await originalFind({ expectedSessionId: "session", scope: { kind: "all" }, categories: [], minSizeBytes: 0 });
    p.find = vi.fn(() => new Promise<Awaited<ReturnType<DuplicatesPort["find"]>>>((resolve) => { finish = resolve; }));
    const scope = { kind: "all" } as const;
    const categories: [] = [];
    const { result } = renderHook(() => useDuplicates(p, "session", scope, categories, 0));
    await act(async () => { await result.current.saveRules([{ kind: "keepNewest" }]); });
    await act(async () => { finish(answer); });
    expect(result.current.rules).toEqual([{ kind: "keepNewest" }]);
  });

  it("lc110_two_refused_saves_return_to_the_stored_rules", async () => {
    const rejects: ((reason: Error) => void)[] = [];
    const p = port({ rules: [{ kind: "deleteRoot" }], setKeepRules: vi.fn(() => new Promise<KeepRule[]>((_, reject) => { rejects.push(reject); })) });
    const scope = { kind: "all" } as const;
    const categories: [] = [];
    const { result } = renderHook(() => useDuplicates(p, "session", scope, categories, 0));
    await waitFor(() => expect(result.current.rules).toEqual([{ kind: "deleteRoot" }]));
    let first!: Promise<boolean | null>;
    let second!: Promise<boolean | null>;
    act(() => { first = result.current.saveRules([{ kind: "keepWork" }]); second = result.current.saveRules([{ kind: "keepNewest" }]); });
    await act(async () => { rejects[1]!(new Error("refused")); expect(await second).toBe(false); });
    await act(async () => { rejects[0]!(new Error("refused")); expect(await first).toBeNull(); });
    expect(result.current.rules).toEqual([{ kind: "deleteRoot" }]);

    const pageRejects: ((reason: Error) => void)[] = [];
    renderView(port({ rules: [{ kind: "deleteRoot" }], setKeepRules: vi.fn(() => new Promise<KeepRule[]>((_, reject) => { pageRejects.push(reject); })) }));
    await screen.findByText("keep.mp4");
    let dialog = await openRules();
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    fireEvent.click(within(await screen.findByRole("menu")).getByRole("menuitem", { name: zhCN.duplicates.ruleKeepWork }));
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.save }));
    dialog = await openRules();
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    fireEvent.click(within(await screen.findByRole("menu")).getByRole("menuitem", { name: zhCN.duplicates.ruleKeepNewest }));
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.save }));
    await act(async () => { pageRejects[1]!(new Error("refused")); });
    await act(async () => { pageRejects[0]!(new Error("refused")); });
    expect(screen.getByText(zhCN.duplicates.rulesSaveFailed)).toBeVisible();
    expect(screen.getByRole("button", { name: "1 条" })).toBeVisible();
  });

  it("lc110_a_folder_stands_once_per_kind", async () => {
    const listFolders = vi.fn(async () => ({ items: [{ id: "a", name: "A" }, { id: "b", name: "B" }], nextCursor: null }));
    render(<KeepRulesDialog open rules={[{ kind: "keepFolder", folder: { id: "a", name: "A" } }, { kind: "keepFolder", folder: { id: "b", name: "B" } }]} sessionId="session" listFolders={listFolders} onCancel={vi.fn()} onSave={vi.fn()} />);
    const dialog = screen.getByRole("dialog");
    const pickA = async () => {
      fireEvent.click(await screen.findByRole("option", { name: "A" }));
      fireEvent.click(screen.getByRole("button", { name: zhCN.duplicates.folderPicker.confirmLabel }));
    };
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    fireEvent.click(within(await screen.findByRole("menu")).getAllByRole("menuitem", { name: zhCN.duplicates.ruleInFolderOption })[0]!);
    await pickA();
    expect(ruleRows(dialog)).toHaveLength(2);
    fireEvent.click(within(ruleRows(dialog)[1]!).getByRole("button", { name: zhCN.duplicates.changeFolder }));
    await pickA();
    expect(ruleRows(dialog)[1]).toHaveTextContent(zhCN.duplicates.ruleKeepFolder("B"));
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    fireEvent.click(within(await screen.findByRole("menu")).getAllByRole("menuitem", { name: zhCN.duplicates.ruleInFolderOption })[1]!);
    await pickA();
    expect(ruleRows(dialog)).toHaveLength(3);
    expect(ruleRows(dialog)[2]).toHaveTextContent(zhCN.duplicates.ruleDeleteFolder("A"));
  });

  it("lc110_the_button_counts_the_rules", async () => {
    renderView(port({ rules: [{ kind: "keepWork" }, { kind: "deleteRoot" }, { kind: "keepNewest" }, { kind: "deleteCopyName" }, { kind: "keepDeepest" }] }));
    expect(await screen.findByRole("button", { name: "5 条" })).toBeVisible();
  });

  it("lc110_add_move_remove_and_reset_in_the_draft", async () => {
    renderView(port());
    const dialog = await openRules();
    expect(ruleRows(dialog)).toHaveLength(4);
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    const menu = await screen.findByRole("menu", { name: zhCN.duplicates.addRule });
    fireEvent.click(within(menu).getByRole("menuitem", { name: zhCN.duplicates.ruleKeepNewest }));
    expect(ruleRows(dialog)).toHaveLength(5);
    const added = ruleRows(dialog).find((row) => row.textContent?.includes(zhCN.duplicates.ruleKeepNewest))!;
    fireEvent.click(within(added).getByRole("button", { name: zhCN.duplicates.moveRuleUp }));
    expect(ruleRows(dialog)[3]?.textContent).toContain(zhCN.duplicates.ruleKeepNewest);
    fireEvent.click(within(ruleRows(dialog)[3]!).getByRole("button", { name: zhCN.duplicates.removeRule }));
    expect(ruleRows(dialog)).toHaveLength(4);
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.resetRules }));
    expect(ruleRows(dialog)).toHaveLength(4);
    expect(ruleRows(dialog).map((row) => row.textContent)).toEqual([
      expect.stringContaining(zhCN.duplicates.ruleKeepWork),
      expect.stringContaining(zhCN.duplicates.ruleDeleteRoot),
      expect.stringContaining(zhCN.duplicates.ruleDeleteSingle),
      expect.stringContaining(zhCN.duplicates.ruleDeleteCopyName),
    ]);
  });

  it("lc110_cancel_changes_nothing", async () => {
    const setKeepRules = vi.fn<DuplicatesPort["setKeepRules"]>();
    renderView(port({ setKeepRules }));
    let dialog = await openRules();
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    const menu = await screen.findByRole("menu", { name: zhCN.duplicates.addRule });
    fireEvent.click(within(menu).getByRole("menuitem", { name: zhCN.duplicates.ruleKeepNewest }));
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.cancel }));
    expect(screen.queryByRole("dialog", { name: zhCN.duplicates.keepRulesTitle })).toBeNull();
    expect(setKeepRules).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "4 条" })).toBeVisible();
    dialog = await openRules();
    expect(ruleRows(dialog)).toHaveLength(4);
  });

  it("lc110_save_changes_the_groups_in_the_same_frame", async () => {
    let resolveSave!: (rules: KeepRule[]) => void;
    const pending = new Promise<KeepRule[]>((resolve) => { resolveSave = resolve; });
    const setKeepRules = vi.fn(() => pending);
    const entries = [
      entry("a", { parentId: "plain", createdAt: "2024-01-01T00:00:00Z" }),
      entry("b", { parentId: "plain", name: "影片 (1).mp4", createdAt: "2024-01-02T00:00:00Z" }),
    ];
    renderView(port({
      rules: [{ kind: "deleteCopyName" }],
      groups: [group(entries)],
      folders: [folder("plain")],
      setKeepRules,
    }));
    const before = await screen.findAllByRole("checkbox", { name: /^移到回收站：/ });
    expect(before.map((box) => (box as HTMLInputElement).checked)).toEqual([false, true]);
    const dialog = await openRules();
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    const menu = await screen.findByRole("menu", { name: zhCN.duplicates.addRule });
    fireEvent.click(within(menu).getByRole("menuitem", { name: zhCN.duplicates.ruleKeepNewest }));
    const added = ruleRows(dialog).find((row) => row.textContent?.includes(zhCN.duplicates.ruleKeepNewest))!;
    fireEvent.click(within(added).getByRole("button", { name: zhCN.duplicates.moveRuleUp }));
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.save }));
    expect(screen.queryByRole("dialog", { name: zhCN.duplicates.keepRulesTitle })).toBeNull();
    const after = screen.getAllByRole("checkbox", { name: /^移到回收站：/ });
    expect(after.map((box) => (box as HTMLInputElement).checked)).toEqual([true, false]);
    expect(setKeepRules).toHaveBeenCalledWith({
      expectedSessionId: "session",
      rules: [{ kind: "keepNewest" }, { kind: "deleteCopyName" }],
    });
    await act(async () => { resolveSave([{ kind: "keepNewest" }, { kind: "deleteCopyName" }]); });
  });

  it("lc110_a_refused_save_brings_the_old_rules_back", async () => {
    let rejectSave!: (error: Error) => void;
    const pending = new Promise<KeepRule[]>((_, reject) => { rejectSave = reject; });
    const entries = [
      entry("a", { parentId: "plain", createdAt: "2024-01-01T00:00:00Z" }),
      entry("b", { parentId: "plain", name: "影片 (1).mp4", createdAt: "2024-01-02T00:00:00Z" }),
    ];
    renderView(port({
      rules: [{ kind: "deleteCopyName" }],
      groups: [group(entries)],
      folders: [folder("plain")],
      setKeepRules: vi.fn(() => pending),
    }));
    await screen.findAllByRole("checkbox", { name: /^移到回收站：/ });
    const dialog = await openRules();
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    const menu = await screen.findByRole("menu", { name: zhCN.duplicates.addRule });
    fireEvent.click(within(menu).getByRole("menuitem", { name: zhCN.duplicates.ruleKeepNewest }));
    fireEvent.click(within(ruleRows(dialog).find((row) => row.textContent?.includes(zhCN.duplicates.ruleKeepNewest))!).getByRole("button", { name: zhCN.duplicates.moveRuleUp }));
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.save }));
    expect(screen.getAllByRole("checkbox", { name: /^移到回收站：/ }).map((box) => (box as HTMLInputElement).checked)).toEqual([true, false]);
    await act(async () => { rejectSave(new Error("refused")); });
    expect(await screen.findByText(zhCN.duplicates.rulesSaveFailed)).toBeVisible();
    await waitFor(() => expect(screen.getAllByRole("checkbox", { name: /^移到回收站：/ }).map((box) => (box as HTMLInputElement).checked)).toEqual([false, true]));
    expect(screen.getByRole("button", { name: "1 条" })).toBeVisible();
  });

  it("lc110_a_folder_kind_asks_for_its_folder", async () => {
    const listFolders = vi.fn(async () => ({
      items: [{ id: "movie", name: "电影" }],
      nextCursor: null,
    }));
    renderView(port({ rules: [] }), { listFolders });
    const dialog = await openRules();
    fireEvent.click(within(dialog).getByRole("button", { name: zhCN.duplicates.addRule }));
    const menu = await screen.findByRole("menu", { name: zhCN.duplicates.addRule });
    fireEvent.click(within(menu).getAllByRole("menuitem", { name: zhCN.duplicates.ruleInFolderOption })[0]!);
    expect(await screen.findByRole("heading", { name: zhCN.duplicates.folderPicker.title })).toBeVisible();
    fireEvent.click(await screen.findByRole("option", { name: "电影" }));
    fireEvent.click(screen.getByRole("button", { name: zhCN.duplicates.folderPicker.confirmLabel }));
    expect(await within(dialog).findByText(zhCN.duplicates.ruleKeepFolder("电影"))).toBeVisible();
  });

  it("lc110_groups_wait_for_the_rules", async () => {
    let resolveRules!: (rules: KeepRule[]) => void;
    const rulesPromise = new Promise<KeepRule[]>((resolve) => { resolveRules = resolve; });
    const duplicates = port({ groups: [group([entry("keep"), entry("remove")])] });
    duplicates.keepRules = vi.fn(() => rulesPromise);
    renderView(duplicates);
    await act(async () => { await Promise.resolve(); });
    expect(duplicates.find).toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "4 条" })).toBeDisabled();
    expect(screen.queryByText("keep.mp4")).toBeNull();
    await act(async () => { resolveRules(defaultKeepRules()); });
    expect(await screen.findByText("keep.mp4")).toBeVisible();
  });

  it("lc110_the_batch_rename_uses_the_same_list", async () => {
    const request: BatchRenameOpenRequest = {
      entries: [{ id: "a", name: "a.txt", kind: "file" }],
      onRenamed: vi.fn(),
      onFinished: vi.fn(),
    };
    const controller: BatchRenameController = {
      port: null,
      request,
      dialogOpen: true,
      busyNotice: false,
      progress: null,
      summary: null,
      failedTargets: null,
      canUndo: false,
      open: vi.fn(),
      closeDialog: vi.fn(),
      stop: vi.fn(),
      startRename: vi.fn(),
      startUndo: vi.fn(),
      retryFailed: vi.fn(),
      showFailed: vi.fn(),
      dismissSummary: vi.fn(),
    };
    render(<BatchRenameDialog sessionId="session" port={null} controller={controller} />);
    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    expect(document.querySelector(".mp-ordered-rule-list.mp-batch-rule-list")).toBeInTheDocument();
    expect(ruleRows(screen.getByRole("dialog"))).toHaveLength(1);
  });
});
