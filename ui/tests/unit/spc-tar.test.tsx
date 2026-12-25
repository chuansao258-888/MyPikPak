import { fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { BatchDialogs } from "../../src/features/files/dialogs/BatchDialogs";
import { TarPackDialog } from "../../src/features/files/dialogs/TarPackDialog";
import type { DrivePort } from "../../src/features/files";
import type { BatchKind } from "../../src/features/files/dialogs/BatchDialogs";
import { renderWithSpace } from "./spc-helpers";

const noop = vi.fn();

function renderTarBatch(kind: BatchKind) {
  return renderWithSpace(
    <BatchDialogs
      sessionId="s"
      drivePort={{ listFolders: undefined } as unknown as DrivePort}
      picker={null}
      confirm={null}
      batch={{
        key: 1,
        kind,
        targetFolderId: null,
        currentParentId: null,
        starred: false,
        results: [
          { entryId: "a", name: "A", outcome: "failed", code: "drive_space_full" },
          { entryId: "b", name: "B", outcome: "skipped" },
        ],
        receipt: null,
      }}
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

it("spc_b04_tar_pack_notice_shows_the_space_sentence", async () => {
  const { openQuota } = renderTarBatch("pack");
  expect(await screen.findByText("云盘空间不足，所选内容未打包")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b04_tar_unpack_notice_shows_the_space_sentence", async () => {
  renderTarBatch("unpack");
  expect(await screen.findByText("云盘空间不足，所选内容未解包")).toBeVisible();
});

it("spc_b04_tar_pack_dialog_shows_space_notice_for_a_quota_rejection", async () => {
  const { openQuota } = renderWithSpace(
    <TarPackDialog
      open
      busy={false}
      originElement={null}
      nameEditable={false}
      error={{ code: "drive_space_full", messageKey: "drive.space_full", retry: "manual" }}
      onClose={noop}
      onSubmit={noop}
    />,
  );
  expect(await screen.findByText("云盘空间不足，所选内容未打包")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b06_tar_notice_rereads_space_once_after_a_refusal", async () => {
  const { refreshSpace } = renderTarBatch("pack");
  await screen.findByText("云盘空间不足，所选内容未打包");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
});
