import { act, fireEvent, renderHook, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { BatchConfirmDialog, SpaceShortfallHint } from "../../src/components";
import { knownTotalBytes, spaceShortfall } from "../../src/domain/driveSpace";
import { createInitialFilesState, type DriveEntry, type DrivePort, type FilesState } from "../../src/features/files";
import { BatchDialogs } from "../../src/features/files/dialogs/BatchDialogs";
import { useBatchOperations } from "../../src/features/files/hooks/useBatchOperations";
import { applyBatchStateChange } from "../../src/features/files/state/selectors";
import { zhCN } from "../../src/locales/zh-CN";
import { GIB, renderWithSpace } from "./spc-helpers";

const noop = vi.fn();

function renderCopyBatch(results: Parameters<typeof BatchDialogs>[0]["batch"] extends infer B
  ? B extends { results: infer R } ? R : never : never) {
  return renderWithSpace(
    <BatchDialogs
      sessionId="s"
      drivePort={{ listFolders: undefined } as unknown as DrivePort}
      picker={null}
      confirm={null}
      batch={{ key: 1, kind: "copy", targetFolderId: "t", currentParentId: null, starred: false, results, receipt: null }}
      canUndoTrash={false}
      hasUndoTrash={false}
      canReconcile={false}
      reconciling={false}
      onCloseBatchStart={noop}
      onSessionChanged={noop}
      onClosePicker={noop}
      onConfirmPicker={noop}
      onCloseConfirm={noop}
      onSubmitConfirm={noop}
      onUndoTrash={noop}
      onRetryFailedBatch={noop}
      onReconcileBatch={noop}
      onCloseBatch={noop}
    />,
  );
}

const failedResults = [
  { entryId: "a", name: "A", outcome: "failed" as const, code: "drive_space_full" },
  { entryId: "b", name: "B", outcome: "failed" as const, code: "not_sent" },
];

it("spc_b04_copy_shows_the_space_notice_with_what_was_not_copied", async () => {
  const { openQuota } = renderCopyBatch(failedResults);
  expect(await screen.findByText("云盘空间不足，2 项未复制")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b05_copy_confirm_shows_one_shortfall_line_and_never_blocks", () => {
  renderWithSpace(
    <BatchConfirmDialog
      open
      title="复制到"
      cancelLabel="取消"
      confirmLabel="复制到"
      removeLabel="移除"
      countText={(count) => `${count} 项`}
      sizeUnknownText={(count) => `${count} 项大小未知`}
      items={[{ id: "a", name: "A", sizeBytes: 70 * GIB }, { id: "b", name: "B", sizeBytes: 10 * GIB }]}
      spaceLabels={zhCN.driveSpace}
      onClose={noop}
      onConfirm={noop}
    />,
  );
  const dialog = within(screen.getByRole("dialog"));
  expect(dialog.getByText("云盘剩余 60.0 GB，可能放不下全部文件。")).toBeVisible();
  expect(dialog.getByRole("button", { name: "复制到" })).toBeEnabled();
});

it("spc_b05_copy_confirm_has_no_shortfall_line_when_a_size_is_unknown", () => {
  renderWithSpace(
    <BatchConfirmDialog
      open
      title="复制到"
      cancelLabel="取消"
      confirmLabel="复制到"
      removeLabel="移除"
      countText={(count) => `${count} 项`}
      sizeUnknownText={(count) => `${count} 项大小未知`}
      items={[{ id: "a", name: "A", sizeBytes: 70 * GIB }, { id: "b", name: "B", sizeBytes: null }]}
      spaceLabels={zhCN.driveSpace}
      onClose={noop}
      onConfirm={noop}
    />,
  );
  const dialog = within(screen.getByRole("dialog"));
  expect(dialog.queryByText(/可能放不下全部文件/)).toBeNull();
  expect(dialog.getByRole("button", { name: "复制到" })).toBeEnabled();
});

it("spc_b05_shortfall_hint_is_silent_when_nothing_overflows", () => {
  const { container } = renderWithSpace(<SpaceShortfallHint needBytes={GIB} labels={zhCN.driveSpace} />);
  expect(container.textContent).toBe("");
});

it("spc_b06_copy_rereads_space_once_after_a_refusal", async () => {
  const { refreshSpace } = renderCopyBatch(failedResults);
  await screen.findByText("云盘空间不足，2 项未复制");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
});

const entries: DriveEntry[] = [
  { id: "a", name: "A", kind: "file", category: "other", sizeBytes: 10, modifiedAt: null, starred: false },
  { id: "b", name: "B", kind: "file", category: "other", sizeBytes: 20, modifiedAt: null, starred: false },
];

function hookHarness(items: DriveEntry[], copyEntries = vi.fn()) {
  const state: FilesState = {
    ...createInitialFilesState("s"),
    parentId: "source",
    loadStatus: "ready",
    items,
    selectedIds: items.map((item) => item.id),
  };
  const stateRef = { current: state };
  const mountedRef = { current: true };
  const updateFiles = vi.fn((updater: (prev: FilesState) => FilesState) => {
    stateRef.current = updater(stateRef.current);
  });
  const drivePort = { copyEntries, listFolders: undefined } as unknown as DrivePort;
  const { result } = renderHook(() => useBatchOperations({
    sessionId: "s",
    drivePort,
    stateRef,
    mountedRef,
    onSessionChangedRef: { current: () => undefined },
    updateFiles,
    selectedEntries: items,
    allSelectedStarred: false,
    announce: vi.fn(),
    showToast: vi.fn(),
    navigateToFolder: vi.fn(),
  }));
  return { result, drivePort };
}

it("spc_b04_copy_single_chunk_refusal_names_what_was_not_copied", async () => {
  const copyEntries = vi.fn().mockRejectedValue({
    code: "drive_space_full", messageKey: "drive.space_full", retry: "manual",
  });
  const { result } = hookHarness(entries, copyEntries);
  act(() => result.current.openPickerForEntries("copy", entries, null));
  act(() => result.current.confirmPicker({ id: "target" }));
  const confirm = result.current.confirm!;
  act(() => result.current.submitConfirm(confirm.items));
  await waitFor(() => expect(result.current.spaceRefusal).toEqual({
    code: "drive_space_full", kind: "copy", count: 2,
  }));
  renderWithSpace(
    <BatchDialogs
      sessionId="s"
      drivePort={{ listFolders: undefined } as unknown as DrivePort}
      picker={null}
      confirm={null}
      batch={null}
      canUndoTrash={false}
      hasUndoTrash={false}
      canReconcile={false}
      reconciling={false}
      onCloseBatchStart={noop}
      onSessionChanged={noop}
      onClosePicker={noop}
      onConfirmPicker={noop}
      onCloseConfirm={noop}
      onSubmitConfirm={noop}
      onUndoTrash={noop}
      onRetryFailedBatch={noop}
      onReconcileBatch={noop}
      onCloseBatch={noop}
      spaceRefusal={result.current.spaceRefusal}
    />,
  );
  expect(await screen.findByText("云盘空间不足，2 项未复制")).toBeVisible();
});

it("spc_b05_copy_confirm_uses_unknown_size_for_folders", () => {
  const items: DriveEntry[] = [
    { id: "f", name: "Folder", kind: "folder", category: "folder", sizeBytes: 0, modifiedAt: null, starred: false },
    { id: "g", name: "Big", kind: "file", category: "other", sizeBytes: 70 * GIB, modifiedAt: null, starred: false },
  ];
  const { result } = hookHarness(items);
  act(() => result.current.openPickerForEntries("copy", items, null));
  act(() => result.current.confirmPicker({ id: "target" }));
  expect(result.current.confirm?.items).toEqual([
    { id: "f", name: "Folder", sizeBytes: null },
    { id: "g", name: "Big", sizeBytes: 70 * GIB },
  ]);
});

it("spc_b03_copy_partial_result_keeps_only_failed_entries_selected", () => {
  const state: FilesState = {
    ...createInitialFilesState("s"),
    loadStatus: "ready",
    selectedIds: ["a", "b", "c"],
  };
  const next = applyBatchStateChange(state, "copy", [
    { entryId: "a", name: "A", outcome: "succeeded" },
    { entryId: "b", name: "B", outcome: "failed", code: "drive_space_full" },
    { entryId: "c", name: "C", outcome: "failed", code: "not_sent" },
  ], "target", false);
  expect(next.selectedIds).toEqual(["b", "c"]);
});

it("spc_b05_shortfall_and_total_ignore_non_finite_sizes", () => {
  expect(spaceShortfall(Number.NaN, { usedBytes: 0, totalBytes: 100 })).toBeNull();
  expect(spaceShortfall(10, { usedBytes: Number.NaN, totalBytes: 100 })).toBeNull();
  expect(spaceShortfall(10, { usedBytes: Number.POSITIVE_INFINITY, totalBytes: 100 })).toBeNull();
  expect(knownTotalBytes([10, Number.NaN])).toBeNull();
  expect(knownTotalBytes([10, -1])).toBeNull();
});
