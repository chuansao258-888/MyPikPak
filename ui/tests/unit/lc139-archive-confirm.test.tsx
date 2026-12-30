import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { ArchivePreviewPage } from "../../src/features/archive";
import type { ArchivePort } from "../../src/features/archive";

// LC-139: 「确认解压」 never stands there while nothing is chosen.
it("lc139_confirm_needs_a_choice", async () => {
  const startExtract = vi.fn().mockResolvedValue({ status: "submitted" });
  const port = {
    listEntries: vi.fn().mockResolvedValue({
      archiveName: "归档包.zip", encrypted: false, passwordRequired: false, usesDefaultDestination: true, nextCursor: null,
      entries: [{ path: "a.txt", isDirectory: false, sizeBytes: 10, modifiedAt: null }],
    }),
    issueOperationId: vi.fn().mockResolvedValue("op-1"),
    startExtract,
    getStatus: vi.fn(),
  } as unknown as ArchivePort;
  render(
    <ArchivePreviewPage sessionId="s1" archiveFileId="arc-1" archiveName="归档包.zip" port={port} canExtract
      onBack={vi.fn()} onOpenFolder={vi.fn()} onSessionChanged={vi.fn()} />,
  );
  const user = userEvent.setup();
  const start = await screen.findByRole("button", { name: "解压" });
  if ((start as HTMLButtonElement).disabled) await user.click(screen.getByRole("button", { name: "全选" }));
  await user.click(screen.getByRole("button", { name: "解压" }));
  expect(await screen.findByRole("button", { name: "确认解压" })).toBeEnabled();

  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("button", { name: "确认解压" })).toBeNull());
  expect(screen.getByRole("button", { name: "解压" })).toBeDisabled();

  // A new choice does not bring the old question back by itself.
  await user.click(screen.getByRole("button", { name: "全选" }));
  expect(screen.queryByRole("button", { name: "确认解压" })).toBeNull();
  expect(startExtract).not.toHaveBeenCalled();
});
