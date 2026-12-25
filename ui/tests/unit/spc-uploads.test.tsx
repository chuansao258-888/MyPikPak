import { render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { UploadConfirmDialog } from "../../src/features/uploads";
import type { UploadAdmission, UploadCandidate } from "../../src/features/uploads";
import { uploads } from "../../src/locales/zh-CN/uploads";
import { resolveMessage, zhCN } from "../../src/locales/zh-CN";

const candidate: UploadCandidate = {
  sourceGrantId: "grant-1",
  kind: "file",
  displayName: "大文件.mkv",
  relativeDir: "",
  fileCount: 1,
  emptyDirectoryCount: 0,
  totalBytes: 1024,
};

const admission: UploadAdmission = {
  requestId: "req-1",
  items: [{ candidate, uploadId: null, errorCode: "drive_space_full", emptyDirectory: false }],
  acceptedCount: 0,
  rejectedCount: 1,
  expandedFileCount: 1,
  emptyDirectoryCount: 0,
};

it("spc_b01_upload_failed_row_uses_the_shared_space_sentence", () => {
  render(
    <UploadConfirmDialog
      candidates={[candidate]}
      target={{ id: null, name: "根目录" }}
      onPick={vi.fn()}
      onRemove={vi.fn()}
      onClose={vi.fn()}
      onConfirm={vi.fn()}
      busy={false}
      hidden={false}
      error={null}
      admission={admission}
    />,
  );
  expect(screen.getByText("大文件.mkv · 云盘空间不足")).toBeVisible();
});

it("spc_b01_move_and_restore_error_keys_use_the_shared_space_sentences", () => {
  expect(uploads.errorKey("drive_space_full")).toBe("drive.space_full");
  expect(resolveMessage(uploads.errorKey("drive_space_full"))).toBe("云盘空间不足");
  expect(resolveMessage("drive.space_full")).toBe("云盘空间不足");
  expect(resolveMessage("drive.traffic_quota")).toBe("流量额度已用完");
  expect(zhCN.driveSpace.sentences.traffic_quota_reached).toBe("流量额度已用完");
  expect(resolveMessage("drive.daily_limit")).toBe("今天的任务数已用完，明天再试");
});
