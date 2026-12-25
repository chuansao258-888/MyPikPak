import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { BatchConfirmDialog, SpaceShortfallHint } from "../../src/components";
import { BatchDialogs } from "../../src/features/files/dialogs/BatchDialogs";
import type { DrivePort } from "../../src/features/files";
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
