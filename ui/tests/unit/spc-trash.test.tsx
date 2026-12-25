import { fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage } from "../../src/features/trash";
import { renderWithSpace } from "./spc-helpers";

it("spc_b04_trash_restore_refusal_shows_the_space_notice_and_reason", async () => {
  const trashPort = {
    list: vi.fn(async () => ({
      items: [{
        id: "t1", name: "旧项目.zip", kind: "file" as const, category: "archive" as const,
        sizeBytes: 10, purgeAt: null, originalParentId: null, originalPathLabel: "根目录",
        retentionLabel: null,
      }],
      nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
    })),
    restore: vi.fn(async () => ({
      status: "restored" as const,
      results: [{ entryId: "t1", name: "旧项目.zip", outcome: "failed" as const, code: "drive_space_full" }],
      targetLabel: "根目录",
    })),
    issueConfirmation: vi.fn(),
    deletePermanently: vi.fn(),
    empty: vi.fn(),
  };
  const { openQuota } = renderWithSpace(
    <TrashPage sessionId="s" trashPort={trashPort} listFolders={vi.fn()} onSessionChanged={vi.fn()} />,
  );
  fireEvent.click(await screen.findByRole("checkbox", { name: "选择 旧项目.zip" }));
  fireEvent.click(screen.getAllByRole("button", { name: "恢复" })[0]!);
  await waitFor(() => expect(document.querySelector(".mp-batch-reason")?.textContent).toBe("云盘空间不足"));
  expect(screen.getAllByText("云盘空间不足").length).toBeGreaterThanOrEqual(2);
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc2_4_trash_restore_rejection_shows_the_space_notice", async () => {
  const trashPort = {
    list: vi.fn(async () => ({
      items: [{
        id: "t1", name: "旧项目.zip", kind: "file" as const, category: "archive" as const,
        sizeBytes: 10, purgeAt: null, originalParentId: null, originalPathLabel: "根目录",
        retentionLabel: null,
      }],
      nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
    })),
    restore: vi.fn(async () => {
      throw { code: "drive_space_full", messageKey: "drive.space_full", retry: "none" };
    }),
    issueConfirmation: vi.fn(),
    deletePermanently: vi.fn(),
    empty: vi.fn(),
  };
  const { openQuota, refreshSpace } = renderWithSpace(
    <TrashPage sessionId="s" trashPort={trashPort} listFolders={vi.fn()} onSessionChanged={vi.fn()} />,
  );
  fireEvent.click(await screen.findByRole("checkbox", { name: "选择 旧项目.zip" }));
  fireEvent.click(screen.getAllByRole("button", { name: "恢复" })[0]!);
  expect(await screen.findByRole("button", { name: "查看空间" })).toBeVisible();
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});
