import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { ArchivePreviewPage } from "../../src/features/archive";
import type { ArchiveEntry, ArchivePort } from "../../src/features/archive";
import { GIB, renderWithSpace } from "./spc-helpers";

const entry = (path: string, isDirectory = false, sizeBytes = 70 * GIB): ArchiveEntry => ({
  path, isDirectory, sizeBytes, modifiedAt: null,
});

function page(entries: ArchiveEntry[]) {
  return {
    archiveName: "归档包.zip",
    encrypted: false,
    passwordRequired: false,
    usesDefaultDestination: true,
    entries,
    nextCursor: null,
  };
}

function fakeArchive(overrides: Partial<ArchivePort> = {}): ArchivePort {
  return {
    listEntries: vi.fn().mockResolvedValue(page([entry("big.bin")])),
    issueOperationId: vi.fn().mockResolvedValue("op-1"),
    startExtract: vi.fn().mockRejectedValue({
      code: "drive_space_full", messageKey: "drive.space_full", retry: "manual",
    }),
    getStatus: vi.fn().mockResolvedValue({
      state: "completed", completedCount: 0, totalCount: 0, extractId: "job-1",
    }),
    ...overrides,
  };
}

function renderArchive(port: ArchivePort, overrides: Parameters<typeof renderWithSpace>[1] = {}) {
  return renderWithSpace(
    <ArchivePreviewPage
      sessionId="session-1"
      archiveFileId="fixture-archive-1"
      archiveName="归档包.zip"
      port={port}
      canExtract
      onBack={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
    overrides,
  );
}

async function openConfirm() {
  await screen.findByText("big.bin");
  fireEvent.click(screen.getByRole("button", { name: "解压" }));
  return screen.findByRole("region", { name: "在线解压" });
}

it("spc_b05_archive_confirm_shows_the_shortfall_of_the_chosen_entries", async () => {
  renderArchive(fakeArchive());
  const confirm = await openConfirm();
  expect(within(confirm).getByText("云盘剩余 60.0 GB，可能放不下全部文件。")).toBeVisible();
  expect(within(confirm).getByRole("button", { name: "确认解压" })).toBeEnabled();
});

it("spc_b05_archive_confirm_has_no_shortfall_line_for_a_folder", async () => {
  renderArchive(fakeArchive({
    listEntries: vi.fn().mockResolvedValue(page([entry("docs", true, 0)])),
  }));
  await screen.findByText("docs");
  fireEvent.click(screen.getByRole("button", { name: "解压" }));
  const confirm = await screen.findByRole("region", { name: "在线解压" });
  expect(within(confirm).queryByText(/可能放不下全部文件/)).toBeNull();
});

it("spc_b04_archive_refusal_reopens_the_panel_and_keeps_the_selection", async () => {
  const user = userEvent.setup();
  const { openQuota } = renderArchive(fakeArchive());
  const confirm = await openConfirm();
  await user.click(within(confirm).getByRole("button", { name: "确认解压" }));
  const reopened = await screen.findByRole("region", { name: "在线解压" });
  expect(await within(reopened).findByText("云盘空间不足，所选内容未解压")).toBeVisible();
  expect(within(reopened).getByText("已选 1 项")).toBeVisible();
  expect(reopened).toBeInTheDocument();
  fireEvent.click(within(reopened).getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b04_archive_refusal_clears_when_the_panel_closes_or_reopens", async () => {
  const user = userEvent.setup();
  renderArchive(fakeArchive());
  const confirm = await openConfirm();
  await user.click(within(confirm).getByRole("button", { name: "确认解压" }));
  const refused = await screen.findByRole("region", { name: "在线解压" });
  await within(refused).findByText("云盘空间不足，所选内容未解压");
  fireEvent.click(within(refused).getByRole("button", { name: "取消" }));
  await waitFor(() => expect(screen.queryByText("云盘空间不足，所选内容未解压")).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "解压" }));
  const reopened = await screen.findByRole("region", { name: "在线解压" });
  expect(within(reopened).queryByText("云盘空间不足，所选内容未解压")).toBeNull();
});

it("spc_b06_archive_rereads_space_once_after_a_refusal", async () => {
  const user = userEvent.setup();
  const { refreshSpace } = renderArchive(fakeArchive());
  const confirm = await openConfirm();
  await user.click(within(confirm).getByRole("button", { name: "确认解压" }));
  const reopened = await screen.findByRole("region", { name: "在线解压" });
  await within(reopened).findByText("云盘空间不足，所选内容未解压");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
});
