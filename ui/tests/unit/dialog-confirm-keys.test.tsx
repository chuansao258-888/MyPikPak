import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BatchConfirmDialog, Button, Dialog, FolderPickerDialog, FormField } from "../../src/components";
import { ConfirmDialog } from "../../src/components/ConfirmDialog";
import { ListItem } from "../../src/components/ListItem";
import { CollectionImportDialog } from "../../src/components/import/CollectionImportDialog";
import { AccountDialog, type AccountPort } from "../../src/features/account";
import { QuotaDialog } from "../../src/features/account/dialogs/QuotaDialog";
import { ArchivePasswordDialog } from "../../src/features/archive/dialogs/ArchivePasswordDialog";
import { BatchRenameDialog } from "../../src/features/batch-rename/BatchRenameDialog";
import type { BatchRenameController } from "../../src/domain/batchRename";
import { ClipboardMagnetDialog } from "../../src/features/clipboard/components/ClipboardMagnetDialog";
import { ClipboardShareCard } from "../../src/features/clipboard/components/ClipboardShareCard";
import { CloudCreateDialog, type CloudPort } from "../../src/features/cloud-downloads";
import { CollectionDeleteDialog } from "../../src/features/collections/components/CollectionDeleteDialog";
import { CollectionMoveDialog } from "../../src/features/collections/components/CollectionMoveDialog";
import { CollectionPickerDialog } from "../../src/features/collections/components/CollectionPickerDialog";
import { CollectionTrashDialog } from "../../src/features/collections/components/CollectionTrashDialog";
import { CleanupDialog } from "../../src/features/duplicates/components/CleanupDialog";
import { DriveDetails } from "../../src/features/files/DriveDetails";
import { NameDialog } from "../../src/features/files/dialogs/NameDialog";
import { TarPackDialog } from "../../src/features/files/dialogs/TarPackDialog";
import { BubbleConfirm } from "../../src/features/floating-bubble/components/BubbleConfirm";
import { HistoryClearDialog } from "../../src/features/history/dialogs/HistoryClearDialog";
import { HistoryDeleteDialog } from "../../src/features/history/dialogs/HistoryDeleteDialog";
import { LibraryManageDialog } from "../../src/features/library/components/LibraryManageDialog";
import { BatchTagDialog, TagDeleteDialog, TagRenameDialog } from "../../src/features/library/components/TagDialogs";
import { PlayerOverlays } from "../../src/features/player/components/PlayerOverlays";
import { ShareCodeDialog } from "../../src/features/search/dialogs/ShareCodeDialog";
import { AboutSection } from "../../src/features/settings/sections/AboutSection";
import { SettingsModal, useSettings } from "../../src/features/settings";
import { ShareCreateDialog } from "../../src/features/shares";
import { ShareDetailDialog } from "../../src/features/shares/dialogs/ShareDetailDialog";
import { DownloadConfirmDialog } from "../../src/features/transfers";
import { TransferDeleteDialog } from "../../src/features/transfers/dialogs/TransferDeleteDialog";
import { TrashConfirmDialog } from "../../src/features/trash/dialogs/TrashConfirmDialog";
import { UploadConfirmDialog } from "../../src/features/uploads/dialogs/UploadConfirmDialog";
import { UploadConflictDialog } from "../../src/features/uploads/dialogs/UploadConflictDialog";
import { zhCN } from "../../src/locales/zh-CN";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";
import { detail as shareDetail, file, now, record, sharePort } from "./share-fixture";
import { port as transferPort, task as transferTask } from "./transfer-fixture";

type FirstFocus = "field" | "confirm" | "panel" | "body";

interface DialogCase {
  name: string;
  ui: (onClose: () => void) => ReactElement;
  /** Where the focus stands once the dialog is ready. `panel`: the confirming button cannot run yet. */
  focus: FirstFocus;
  /** Waits for data and brings the dialog on screen (a trigger to press). */
  ready?: () => Promise<unknown> | void;
  /** Fills in what the confirming button waits for. */
  fill?: () => Promise<unknown> | void;
  /** No confirming action: Enter on the panel does nothing at all. */
  informs?: true;
  /** LC-125: the yes of its own field handler closes the dialog at once. */
  closesOnYes?: true;
}

const noop = () => undefined;
const drive = { id: "entry-1", name: "fixture.bin", kind: "file", category: "other", sizeBytes: 100, modifiedAt: null, starred: false } as const;
const tag = { entityId: 7, kind: "tag" as const, name: "旧标签", count: 2, avatarEntryId: null, recentFolderIds: [] };
const typeInto = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });

function cloudPort(): CloudPort {
  return {
    pickTorrent: vi.fn().mockResolvedValue({ cancelled: true, grantId: null, displayName: null }),
    precheck: vi.fn().mockResolvedValue([]),
    createTasks: vi.fn().mockResolvedValue([]),
    reconcileSubmission: vi.fn().mockResolvedValue({ operationId: "op", outcome: "unknown", taskId: null }),
    listTasks: vi.fn().mockResolvedValue({ tasks: [], nextCursor: null, pending: [] }),
    subscribe: vi.fn(() => () => undefined),
    setPolling: vi.fn().mockResolvedValue({ enabled: true }),
    removeTask: vi.fn().mockResolvedValue(true),
    readClipboardMagnet: vi.fn().mockResolvedValue(null),
  };
}

const renameEntry = { ...drive, id: "a", name: "a.txt", kind: "file" as const };
function renameController(onClose: () => void, overrides: Partial<BatchRenameController>): BatchRenameController {
  return {
    port: null, dialogOpen: true, progress: null, summary: null, failedTargets: null, canUndo: false,
    request: { entries: [renameEntry], origin: null, onSettled: noop } as unknown as BatchRenameController["request"],
    open: noop, closeDialog: onClose, stop: noop, startRename: noop, startUndo: noop, retryFailed: noop,
    showFailed: noop, dismissSummary: noop, ...overrides,
  } as BatchRenameController;
}

const pickerLabels = {
  title: "选择文件夹", confirmLabel: "移动到这里", rootLabel: "全部文件", cancelLabel: "取消", backLabel: "返回",
  currentLocationLabel: (name: string) => name, loadingLabel: "加载中", emptyLabel: "空", emptyHint: "可选", retryLabel: "重试", reloadLabel: "重新加载",
};

const settingsPort = createSyntheticSettingsPort();
function SettingsHost({ onClose }: { onClose: () => void }) {
  const settings = useSettings({ port: settingsPort, sessionId: "s1", open: true });
  return <SettingsModal open port={settingsPort} settings={settings} orderSettingGlobal={false} viewSettingGlobal={false} onClose={onClose} />;
}

const importBrowser = {
  path: [{ id: null, name: "全部文件" }], rows: [], selected: new Map(), nextCursor: null, loadStatus: "ready", appendStatus: "exhausted",
  notice: "", focusId: null, scopeKey: "scope", searchQuery: "", setSearchQuery: noop, setNotice: noop, setFocusId: noop, loadMore: noop, toggle: noop,
  enter: noop, back: noop, reset: noop, retry: noop, selectedParent: () => null,
};

const CASES: DialogCase[] = [
  { name: "ConfirmDialog", focus: "confirm",
    ui: (onClose) => <ConfirmDialog title="确认" confirmLabel="好" cancelLabel="取消" onConfirm={noop} onClose={onClose} /> },
  { name: "BatchConfirmDialog", focus: "confirm",
    ui: (onClose) => <BatchConfirmDialog open title="移动" items={[{ id: "a", name: "a", sizeBytes: 1 }]} countText={String} sizeUnknownText={String}
      confirmLabel="移动" cancelLabel="取消" removeLabel="移除" onConfirm={noop} onClose={onClose} /> },
  { name: "FolderPickerDialog", focus: "confirm",
    ready: () => waitFor(() => expect(screen.getByRole("button", { name: "移动到这里" })).toBeEnabled()),
    ui: (onClose) => <FolderPickerDialog open mode="copy" sourceIds={[]} sessionId="s" labels={pickerLabels} originElement={null}
      listFolders={async () => ({ items: [{ id: "f", name: "子文件夹" }], nextCursor: null })} onClose={onClose} onConfirm={noop} /> },
  // The browser puts the focus on its list, where the arrow keys and Enter belong to the rows.
  { name: "CollectionImportDialog", focus: "body",
    ui: (onClose) => <CollectionImportDialog open collectionName="片单" labels={zhCN.shell.import} onClose={onClose} onConfirm={noop}
      browser={{ ...importBrowser, selected: new Map([["file", drive]]) } as never} /> },
  { name: "QuotaDialog", focus: "confirm",
    ui: (onClose) => <QuotaDialog open quota={null} onClose={onClose} onFindDuplicates={noop} /> },
  { name: "ArchivePasswordDialog", focus: "field",
    ui: (onClose) => <ArchivePasswordDialog passwordOpen unlocking={false} passwordInput="密码" passwordError={null}
      setPasswordOpen={onClose} setPasswordInput={noop} setPasswordError={noop} submitPassword={noop} /> },
  { name: "BatchRenameDialog", focus: "panel",
    fill: async () => {
      fireEvent.click(screen.getByRole("button", { name: "添加" }));
      typeInto("文本", "-x");
      await waitFor(() => expect(document.querySelector("[data-dialog-confirm]")).toBeEnabled());
    },
    ui: (onClose) => <BatchRenameDialog sessionId="s" port={null} controller={renameController(onClose, {})} /> },
  { name: "ClipboardMagnetDialog", focus: "confirm",
    ui: (onClose) => <ClipboardMagnetDialog sessionId="s" port={{ createTasks: vi.fn() }} target={{ id: null, name: "全部文件" }}
      hit={{ kind: "magnet", grantId: "g", fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678", displayName: "演示" }}
      onTargetChange={noop} onOpenAdvanced={noop} onOpenTasks={noop} onClose={onClose} /> },
  { name: "ClipboardShareCard", focus: "confirm",
    ready: () => screen.findByText("夏日旅行"),
    ui: (onClose) => (
      <Dialog open labelledBy="mp-share-test-title" onClose={onClose}>
        <ClipboardShareCard
          sessionId="s"
          share={{ grantId: "g-share", hasPasscode: false }}
          titleId="mp-share-test-title"
          port={{
            openShare: async () => ({ status: "ok", title: "夏日旅行", itemCount: 2, sizeBytes: 1024 }),
            saveShare: vi.fn(async () => ({
              savedCount: 2,
              targetPathLabel: "Pack From Shared",
              landedFolder: { id: "pf", name: "Pack From Shared" },
              moveFailed: false,
            })),
            viewShare: vi.fn(async () => undefined),
          }}
          onOpenFolder={noop}
          onClose={onClose}
        />
      </Dialog>
    ) },
  { name: "CloudCreateDialog", focus: "field",
    ui: (onClose) => <CloudCreateDialog sessionId="s" port={cloudPort()} target={{ id: null, name: "全部文件" }} canReconcile
      onClose={onClose} onCreated={noop} onOpenTasks={noop} onTargetChange={noop} onSessionChanged={noop} /> },
  { name: "CollectionDeleteDialog", focus: "confirm",
    ui: (onClose) => <CollectionDeleteDialog name="片单" preview={{ descendants: 0, distinctItems: 1 } as never} onCancel={onClose} onConfirm={noop} /> },
  { name: "CollectionMoveDialog", focus: "confirm",
    ui: (onClose) => <CollectionMoveDialog tree={[]} movingId="x" onClose={onClose} onMove={async () => undefined} /> },
  { name: "CollectionPickerDialog", focus: "confirm",
    ready: () => act(async () => { await Promise.resolve(); }),
    ui: (onClose) => <CollectionPickerDialog sessionId="s" entryIds={["e"]} onClose={onClose}
      port={{ listTree: async () => [], entryMemberships: async () => [], create: vi.fn(), setMemberships: vi.fn() } as never} /> },
  { name: "CollectionTrashDialog", focus: "confirm",
    ui: (onClose) => <CollectionTrashDialog open count={2} onClose={onClose} onConfirm={noop} /> },
  { name: "CleanupDialog", focus: "confirm",
    ui: (onClose) => <CleanupDialog open count={2} bytes={10} membershipCount={0} pending={false} onCancel={onClose} onConfirm={noop} /> },
  { name: "NameDialog", focus: "field", fill: () => typeInto("文件夹名称", "新的"),
    ui: (onClose) => <NameDialog open mode="create" onClose={onClose} onSubmit={noop} /> },
  { name: "TarPackDialog", focus: "field",
    ui: (onClose) => <TarPackDialog open originElement={null} onClose={onClose} onSubmit={noop} /> },
  { name: "BubbleConfirm", focus: "confirm",
    ui: (onClose) => <BubbleConfirm mode="clear" tab="download" rows={[]} busy={false} onCancel={onClose} onConfirm={noop} /> },
  { name: "HistoryClearDialog", focus: "confirm",
    ui: (onClose) => <HistoryClearDialog onCancel={onClose} onConfirm={noop}
      confirm={{ scope: { kind: "all" }, token: "t", affectedCount: 3, loadingToken: false, submitting: false, notice: null, origin: null }} /> },
  { name: "HistoryDeleteDialog", focus: "confirm",
    ui: (onClose) => <HistoryDeleteDialog onCancel={onClose} onConfirm={noop}
      confirm={{ entryIds: ["a"], entryName: null, submitting: false, origin: null } as never} /> },
  { name: "TagRenameDialog", focus: "field", closesOnYes: true,
    ui: (onClose) => <TagRenameDialog open tag={tag} port={{ tagRename: vi.fn() }} sessionId="s" originElement={null} onClose={onClose} onSaved={noop} /> },
  { name: "TagDeleteDialog", focus: "confirm",
    ui: (onClose) => <TagDeleteDialog open tag={tag} port={{ tagDelete: vi.fn() }} sessionId="s" originElement={null} onClose={onClose} onSaved={noop} /> },
  { name: "BatchTagDialog", focus: "field", fill: () => {
    const field = document.querySelector<HTMLInputElement>(".mp-dialog-panel input")!;
    fireEvent.change(field, { target: { value: "新标签" } });
  },
    ui: (onClose) => <BatchTagDialog open works={[]} port={{ workDetails: vi.fn(), tagsEdit: vi.fn().mockResolvedValue({ tags: [] }) }} sessionId="s" tagOptions={[]}
      originElement={null} onClose={onClose} onSaved={noop} /> },
  { name: "PlayerOverlays", focus: "confirm",
    ui: (onClose) => <PlayerOverlays playerState={{} as never} recoveredNotice={false} actionNotice={null}
      qualityFallbackOpen={false} subtitleFailedOpen={false} externalDialogOpen externalPlayers={[{ id: "vlc", name: "VLC" } as never]}
      externalBtnRef={{ current: null }} onRestartFromBeginning={noop} onDismissResumeNotice={noop} onRefreshStream={noop}
      onReconnectStream={noop} onDismissQualityFallback={noop} onDismissSubtitleFailed={noop}
      onCloseExternalDialog={onClose} onConfirmExternalPlayer={noop} /> },
  { name: "ShareCodeDialog", focus: "field",
    ui: (onClose) => <ShareCodeDialog open sessionId="s" resolve={vi.fn()} originElement={null} onClose={onClose} onValid={noop} onSessionChanged={noop} /> },
  { name: "AboutSection", focus: "confirm",
    ready: () => { fireEvent.click(screen.getByRole("button", { name: "清理缓存" })); },
    ui: () => <AboutSection appVersion="0" buildChannel="beta"
      cacheBytes={1024} canClearCache cacheClearing={false} cacheClearedMsg={null} onClearCache={async () => undefined} /> },
  { name: "ShareCreateDialog", focus: "confirm",
    ui: (onClose) => <ShareCreateDialog entries={[file]} sessionId="s" port={sharePort({ create: vi.fn() })} now={now}
      onClose={onClose} onChanged={noop} onSessionChanged={noop} /> },
  { name: "ShareDetailDialog", focus: "confirm",
    ready: () => waitFor(() => expect(document.querySelector("[data-dialog-confirm]")).toHaveFocus()),
    ui: (onClose) => <ShareDetailDialog id="share-a" sessionId="s" port={sharePort({ get: vi.fn().mockResolvedValue(shareDetail) })}
      now={now} initialRecord={record} onClose={onClose} onChanged={noop} onRevoke={noop} onSessionChanged={noop} /> },
  // The user's report: the download dialog stood on ✕. Its folder arrives late, the button takes the focus then.
  { name: "DownloadConfirmDialog", focus: "confirm",
    ready: () => waitFor(() => expect(screen.getByRole("button", { name: "确认下载" })).toBeEnabled()),
    ui: (onClose) => <DownloadConfirmDialog entries={[drive]} sessionId="s" transferPort={transferPort()} onClose={onClose}
      onStartDownload={noop} onSessionChanged={noop} /> },
  { name: "TransferDeleteDialog", focus: "confirm",
    ui: (onClose) => <TransferDeleteDialog tasks={[transferTask()]} onExecute={noop} onClose={onClose} /> },
  { name: "TrashConfirmDialog 永久删除", focus: "confirm",
    ui: (onClose) => <TrashConfirmDialog confirm={{ mode: "delete_selected", count: 2, name: null, origin: null } as never} onSubmit={noop} onClose={onClose} /> },
  { name: "TrashConfirmDialog 清空回收站", focus: "confirm",
    ui: (onClose) => <TrashConfirmDialog confirm={{ mode: "empty", count: 9, origin: null } as never} onSubmit={noop} onClose={onClose} /> },
  { name: "UploadConfirmDialog", focus: "confirm",
    ui: (onClose) => <UploadConfirmDialog
      candidates={[{ sourceGrantId: "source", displayName: "photo.jpg", relativeDir: "", kind: "file", fileCount: 1, emptyDirectoryCount: 0, totalBytes: 1 }]}
      target={{ id: null, name: "根目录" }} chooseTarget={noop} onPick={noop} onRemove={noop} onClose={onClose} onConfirm={noop}
      hidden={false} error={null} admission={null} /> },
  { name: "UploadConflictDialog", focus: "confirm",
    ui: (onClose) => <UploadConflictDialog open name="同名.pdf" count={1} onCancel={onClose} onKeepBoth={noop} onSkip={noop} /> },
  // Dialogs that only inform or hold several actions of equal rank: nothing to confirm.
  { name: "AccountDialog", focus: "body", informs: true,
    ui: (onClose) => <AccountDialog open sessionId="s" accountLabel="测试账号" port={{} as AccountPort} onClose={onClose} onViewQuota={noop} onRequestLogout={noop}
      summaryState={{ summary: null, loading: false, error: null, reload: async () => undefined } as never} /> },
  { name: "DriveDetails", focus: "body", informs: true,
    ui: (onClose) => <DriveDetails result={null} initialEntry={drive as never} previewUrl={null} close={onClose} retry={noop} navigate={noop} /> },
  { name: "LibraryManageDialog", focus: "body", informs: true,
    ui: (onClose) => <LibraryManageDialog open roots={[]} locations={{}} workCounts={{}} onClose={onClose} onRemove={noop} onImport={noop} /> },
  { name: "SettingsModal", focus: "body", informs: true,
    ready: () => screen.findByText("常规").catch(() => undefined),
    ui: (onClose) => <SettingsHost onClose={onClose} /> },
];

const panel = () => document.querySelector<HTMLElement>(".mp-dialog-panel")!;
const confirm = () => panel().querySelector<HTMLButtonElement>("[data-dialog-confirm]");
const focused = () => document.activeElement as HTMLElement;

/** Counts the presses of the confirming button and keeps them from running the feature. */
let confirmed = 0;
const countConfirm = (event: MouseEvent) => {
  if (!(event.target instanceof Element) || !event.target.closest("[data-dialog-confirm]")) return;
  confirmed += 1;
  event.stopPropagation();
  event.preventDefault();
};

beforeEach(() => {
  confirmed = 0;
  window.addEventListener("click", countConfirm, true);
});

afterEach(() => {
  window.removeEventListener("click", countConfirm, true);
  cleanup();
  fireEvent.keyUp(window, { key: "Enter" });
});

async function open(entry: DialogCase, onClose = vi.fn()) {
  render(entry.ui(onClose));
  await entry.ready?.();
  await waitFor(() => expect(panel()).toBeInTheDocument());
  return onClose;
}

function expectFirstFocus(entry: DialogCase) {
  const element = focused();
  expect(panel().contains(element), "the focus is inside the dialog").toBe(true);
  expect(element.matches(".mp-detail-close, [data-dialog-cancel]"), "never ✕ and never 取消").toBe(false);
  expect(element.textContent?.trim()).not.toBe("取消");
  if (entry.focus === "confirm") expect(element).toBe(confirm());
  if (entry.focus === "panel") expect(element).toBe(panel());
  if (entry.focus === "field") {
    expect(element.matches("input, textarea")).toBe(true);
    expect(element).not.toHaveAttribute("enterkeyhint");
  }
}

describe("KBD-2 / KBD-3: every dialog opens on its field or its confirming button, Enter only means yes", () => {
  it.each(CASES)("$name", async (entry) => {
    const user = userEvent.setup();
    // The key press that opens the dialog is still down, then the system repeats it.
    fireEvent.keyDown(document.body, { key: "Enter" });
    const onClose = await open(entry);
    expectFirstFocus(entry);
    expect(fireEvent.keyDown(focused(), { key: "Enter", repeat: true }), "a held key is taken").toBe(false);
    // Q7: only its repeats belong to the opening press, also with a modifier added.
    expect(fireEvent.keyDown(focused(), { key: "Enter", ctrlKey: true, repeat: true })).toBe(false);
    expect(confirmed).toBe(0);
    fireEvent.keyUp(focused(), { key: "Enter" });

    if (entry.informs) {
      expect(confirm()).toBeNull();
      act(() => panel().focus());
      await user.keyboard("{Enter}");
      await user.keyboard("{Control>}{Enter}{/Control}");
      expect(onClose).not.toHaveBeenCalled();
      expect(panel()).toBeInTheDocument();
      return;
    }

    const field = focused();
    if (confirm()!.disabled) {
      await user.keyboard("{Enter}");
      expect(confirmed, "nothing to confirm yet").toBe(0);
      expect(onClose).not.toHaveBeenCalled();
    }
    await entry.fill?.();
    expect(confirm()).toBeInTheDocument();

    if (entry.name === "CloudCreateDialog") {
      // Several lines: Enter makes a new line, Ctrl+Enter confirms (its button waits for the check of the lines).
      expect(fireEvent.keyDown(field, { key: "Enter" })).toBe(true);
      fireEvent.keyUp(field, { key: "Enter" });
      expect(confirmed).toBe(0);
      expect(fireEvent.keyDown(field, { key: "Enter", ctrlKey: true })).toBe(false);
      return;
    }
    expect(confirm()).toBeEnabled();
    act(() => (entry.focus === "field" ? field : entry.focus === "confirm" ? confirm()! : panel()).focus());
    // A field may confirm through its own handler; both ways count as one yes.
    if (entry.focus === "field") {
      expect(fireEvent.keyDown(field, { key: "Enter" })).toBe(false);
      fireEvent.keyUp(field, { key: "Enter" });
    } else if (entry.focus !== "body") {
      await user.keyboard("{Enter}");
      expect(confirmed, "Enter confirms once").toBe(1);
    }
    expect(onClose).toHaveBeenCalledTimes(entry.closesOnYes ? 1 : 0);
    onClose.mockClear();
    // A field that adds an entry is empty again after its Enter.
    await waitFor(async () => {
      if (confirm()!.disabled) await entry.fill?.();
      expect(confirm()).toBeEnabled();
    });
    const before = confirmed;
    act(() => panel().focus());
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(confirmed, "Ctrl+Enter confirms from the panel").toBe(before + 1);
    expect(fireEvent.keyDown(confirm()!, { key: "Enter", repeat: true })).toBe(false);
    expect(confirmed).toBe(before + 1);
  });
});

describe("KBD-2 / KBD-3 on the shared dialog", () => {
  const shared = (props: { onConfirm?: () => void; onClose?: () => void; disabled?: boolean; own?: ReactElement }) => (
    <Dialog open title="标题" closeLabel="关闭" onClose={props.onClose ?? noop} footer={<>
      <Button variant="secondary" data-dialog-cancel>取消</Button>
      <Button variant="primary" data-dialog-confirm disabled={props.disabled} onClick={props.onConfirm}>确定</Button>
    </>}>{props.own}</Dialog>
  );

  beforeEach(() => window.removeEventListener("click", countConfirm, true));

  it("a new Enter in a one-line field confirms once, also when the field has its own Enter", async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    const { rerender } = render(shared({ onConfirm, own: <FormField label="名称" value="a" onChange={noop} /> }));
    expect(screen.getByLabelText("名称")).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(onConfirm).toHaveBeenCalledTimes(1);
    const own = vi.fn();
    rerender(shared({ onConfirm, own: <FormField label="名称" value="a" onChange={noop} onEnter={own} /> }));
    await user.keyboard("{Enter}");
    expect(own).toHaveBeenCalledTimes(1);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("Q1 Enter in the name cell of 批量重命名 ends the cell and starts nothing", async () => {
    const user = userEvent.setup();
    const startRename = vi.fn();
    render(<BatchRenameDialog sessionId="s" port={null} controller={renameController(noop, { startRename })} />);
    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    typeInto("文本", "-x");
    await waitFor(() => expect(confirm()).toBeEnabled());
    const cell = panel().querySelector<HTMLElement>(".mp-batch-name--editable")!;
    fireEvent.doubleClick(cell);
    const name = within(cell).getByRole("textbox");
    await user.clear(name);
    await user.type(name, "自己取的名.txt{Enter}");
    expect(startRename).not.toHaveBeenCalled();
    await waitFor(() => expect(cell).toHaveTextContent("自己取的名.txt"));
    await waitFor(() => expect(confirm()).toBeEnabled());
    fireEvent.click(confirm()!);
    expect(startRename).toHaveBeenCalledExactlyOnceWith([expect.objectContaining({ entryId: "a", newName: "自己取的名.txt" })]);
  });

  it.each(["Control", "Meta"])("R17-F5 A8 %s+Enter confirms from a batch rename checkbox", async (modifier) => {
    const user = userEvent.setup();
    const startRename = vi.fn();
    render(<BatchRenameDialog sessionId="s" port={null} controller={renameController(noop, { startRename })} />);
    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    typeInto("文本", "-x");
    await waitFor(() => expect(confirm()).toBeEnabled());
    const choice = within(panel()).getAllByRole("checkbox")[0]!;
    const wasChecked = (choice as HTMLInputElement).checked;
    choice.focus();
    await user.keyboard("{Enter}");
    expect((choice as HTMLInputElement).checked).toBe(wasChecked);
    expect(startRename).not.toHaveBeenCalled();
    await user.keyboard(`{${modifier}>}{Enter}{/${modifier}}`);
    expect((choice as HTMLInputElement).checked).toBe(wasChecked);
    expect(startRename).toHaveBeenCalledExactlyOnceWith([expect.objectContaining({ entryId: "a" })]);
  });

  it("Q12 Esc in the name cell of 批量重命名 ends the cell and keeps the dialog", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<BatchRenameDialog sessionId="s" port={null} controller={renameController(onClose, {})} />);
    const cell = panel().querySelector<HTMLElement>(".mp-batch-name--editable")!;
    fireEvent.doubleClick(cell);
    await user.type(within(cell).getByRole("textbox"), "x{Escape}");
    expect(within(cell).queryByRole("textbox")).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  });

  it("Q7 a new press counts also when the keyup of the last one was lost", async () => {
    const onConfirm = vi.fn();
    fireEvent.keyDown(document.body, { key: "Enter" });
    render(shared({ onConfirm, own: <FormField label="名称" value="a" onChange={noop} /> }));
    fireEvent.keyDown(focused(), { key: "Enter", repeat: true });
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.keyDown(focused(), { key: "Enter" });
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  it("Q11 the merge question of 重命名标签 ignores a press that began before it appeared", async () => {
    const user = userEvent.setup();
    const tagRename = vi.fn(() => new Promise(() => undefined));
    render(<TagRenameDialog open tag={tag} port={{ tagRename } as never} sessionId="s" originElement={null}
      knownTags={[{ entityId: 8, name: "新标签", count: 3 }]} onClose={noop} onSaved={noop} />);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "新标签" } });
    // LC-125 R4: a name the page knows is asked about before anything is sent; the press is still down.
    fireEvent.keyDown(focused(), { key: "Enter" });
    expect(tagRename).not.toHaveBeenCalled();
    expect(screen.queryByRole("textbox")).toBeNull();
    fireEvent.keyDown(focused(), { key: "Enter", repeat: true });
    fireEvent.keyUp(focused(), { key: "Enter" });
    expect(tagRename).not.toHaveBeenCalled();
    await user.keyboard("{Enter}");
    expect(tagRename).toHaveBeenLastCalledWith(expect.objectContaining({ confirmMerge: true }));
  });

  it("does nothing while the button is disabled and never closes", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onConfirm = vi.fn();
    render(shared({ onConfirm, onClose, disabled: true }));
    expect(panel()).toHaveFocus();
    await user.keyboard("{Enter}");
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(onConfirm).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("the button takes the focus once it can run, unless the user has moved on", async () => {
    const { rerender } = render(shared({ disabled: true }));
    expect(panel()).toHaveFocus();
    rerender(shared({ disabled: false }));
    await waitFor(() => expect(screen.getByRole("button", { name: "确定" })).toHaveFocus());
    cleanup();
    const second = render(shared({ disabled: true }));
    act(() => screen.getByRole("button", { name: "取消" }).focus());
    second.rerender(shared({ disabled: false }));
    await act(async () => { await Promise.resolve(); });
    expect(screen.getByRole("button", { name: "取消" })).toHaveFocus();
  });

  it("Enter presses 取消 or ✕ only when the user has moved the focus there with Tab", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onConfirm = vi.fn();
    render(shared({ onClose, onConfirm }));
    expect(screen.getByRole("button", { name: "确定" })).toHaveFocus();
    await user.tab({ shift: true });
    expect(screen.getByRole("button", { name: "取消" })).toHaveFocus();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("a search field keeps its Enter, Ctrl+Enter confirms from it", async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    render(shared({ onConfirm, own: <input aria-label="搜索" enterKeyHint="search" /> }));
    expect(screen.getByRole("button", { name: "确定" })).toHaveFocus();
    act(() => screen.getByLabelText("搜索").focus());
    await user.keyboard("{Enter}");
    expect(onConfirm).not.toHaveBeenCalled();
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("a card with an acknowledgement box confirms only after it is ticked", async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    render(<ConfirmDialog tier="irreversible" title="清空" acknowledgementLabel="我明白" confirmLabel="清空" cancelLabel="取消"
      onConfirm={onConfirm} onClose={noop} />);
    expect(panel()).toHaveFocus();
    await user.keyboard("{Enter}");
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(onConfirm).not.toHaveBeenCalled();
    await user.tab();
    expect(screen.getByRole("checkbox")).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(onConfirm).not.toHaveBeenCalled();
    await user.keyboard(" ");
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(onConfirm).toHaveBeenCalledTimes(1);
    await user.keyboard("{Enter}");
    expect(onConfirm).toHaveBeenCalledTimes(2);
  });

  it.each(["checkbox", "radio"])("LC-64 Enter on a %s confirms like in a one-line field, and a disabled button stays silent", async (type) => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    const own = <input type={type} aria-label="片单 A" defaultChecked />;
    const { rerender } = render(shared({ onConfirm, own }));
    act(() => screen.getByLabelText("片单 A").focus());
    await user.keyboard("{Enter}");
    expect(onConfirm).toHaveBeenCalledOnce();
    expect(screen.getByLabelText("片单 A")).toBeChecked();
    rerender(shared({ onConfirm, own, disabled: true }));
    await user.keyboard("{Enter}");
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  it("LC-64 a list row and a select keep their own Enter", async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    const onOpen = vi.fn();
    render(shared({ onConfirm, own: <>
      <ListItem label="子文件夹" onOpen={onOpen} />
      <select aria-label="排序"><option>名称</option></select>
    </> }));
    act(() => screen.getByRole("option", { name: "子文件夹" }).focus());
    await user.keyboard("{Enter}");
    expect(onOpen).toHaveBeenCalledOnce();
    act(() => screen.getByLabelText("排序").focus());
    await user.keyboard("{Enter}");
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("LC-64 加入片单: Enter after a click on a list saves the choice", async () => {
    const user = userEvent.setup();
    const setMemberships = vi.fn().mockResolvedValue(undefined);
    render(<CollectionPickerDialog sessionId="s" entryIds={["e"]} onClose={noop}
      port={{ listTree: async () => [{ id: "list", name: "旅行", parentId: null, position: 0 }], entryMemberships: async () => [], create: vi.fn(), setMemberships } as never} />);
    await user.click(await screen.findByRole("checkbox", { name: /旅行/ }));
    expect(screen.getByRole("checkbox", { name: /旅行/ })).toHaveFocus();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(setMemberships).toHaveBeenCalledOnce());
  });

  it("a held Space never presses the button either", () => {
    fireEvent.keyDown(document.body, { key: " " });
    render(shared({}));
    expect(fireEvent.keyDown(focused(), { key: " ", repeat: true })).toBe(false);
    fireEvent.keyUp(window, { key: " " });
    expect(fireEvent.keyDown(focused(), { key: " " })).toBe(true);
    fireEvent.keyUp(window, { key: " " });
  });
});
