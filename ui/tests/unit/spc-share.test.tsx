import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ExternalSharePage } from "../../src/features/shares";
import type { ResolveShare } from "../../src/features/shares/state/types";
import type { SharedFile } from "../../src/features/shares/types";
import { sharePort } from "./share-fixture";
import { GIB, renderWithSpace } from "./spc-helpers";

const huge: SharedFile = { id: "a", kind: "file", name: "大文件.mkv", sizeBytes: 70 * GIB };
const folder: SharedFile = { id: "b", kind: "folder", name: "旅行照片", sizeBytes: null };

function snapshot(items: SharedFile[]): ResolveShare {
  return { status: "ok", snapshot: { titleLabel: null, items } };
}

function renderShare(items: SharedFile[], save: ReturnType<typeof refusingSave>, overrides: Parameters<typeof renderWithSpace>[1] = {}) {
  return renderWithSpace(
    <ExternalSharePage
      shareCode="DEMO-external"
      sessionId="session"
      port={sharePort({ resolve: vi.fn(async () => snapshot(items)), save })}
      listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))}
      onBack={vi.fn()}
      onContentRevision={vi.fn()}
    />,
    overrides,
  );
}

async function saveSelected() {
  const button = await screen.findByRole("button", { name: "保存到网盘" });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
}

function refusingSave() {
  return vi.fn(async ({ itemIds }: { itemIds: string[] }) => ({
    results: itemIds.map((entryId) => ({
      entryId, name: huge.name, outcome: "failed" as const, code: "drive_space_full",
    })),
    savedCount: 0,
    targetPathLabel: "全部文件", createdIds: [], landedFolder: null, moveFailed: false,
  }));
}

it("spc_b04_share_page_shows_the_space_notice_and_keeps_the_selection", async () => {
  const save = refusingSave();
  const { openQuota } = renderShare([huge], save);
  const item = await screen.findByRole("option", { name: /大文件/ });
  fireEvent.click(item);
  expect(item).toHaveAttribute("aria-selected", "true");
  await saveSelected();
  expect(await screen.findByText("云盘空间不足，1 项未保存")).toBeVisible();
  expect(screen.getByRole("option", { name: /大文件/ })).toHaveAttribute("aria-selected", "true");
  fireEvent.click(screen.getByRole("button", { name: "查看空间" }));
  expect(openQuota).toHaveBeenCalledTimes(1);
});

it("spc_b03_share_partial_save_keeps_only_failed_entries_selected", async () => {
  const save = vi.fn(async ({ itemIds }: { itemIds: string[] }) => ({
    results: itemIds.map((entryId) => entryId === "a"
      ? { entryId, name: huge.name, outcome: "succeeded" as const }
      : { entryId, name: folder.name, outcome: "failed" as const, code: "drive_space_full" }),
    savedCount: itemIds.includes("a") ? 1 : 0,
    targetPathLabel: "全部文件", createdIds: [], landedFolder: null, moveFailed: false,
  }));
  renderShare([huge, folder], save as unknown as ReturnType<typeof refusingSave>);
  fireEvent.click(await screen.findByRole("option", { name: /大文件/ }));
  fireEvent.click(screen.getByRole("option", { name: /旅行照片/ }), { ctrlKey: true });
  await saveSelected();
  expect(await screen.findByText("云盘空间不足，1 项未保存")).toBeVisible();
  expect(screen.getByRole("option", { name: /大文件/ })).toHaveAttribute("aria-selected", "false");
  expect(screen.getByRole("option", { name: /旅行照片/ })).toHaveAttribute("aria-selected", "true");
});

it("spc_b05_share_page_shows_the_shortfall_only_when_every_size_is_known", async () => {
  renderShare([huge], vi.fn() as unknown as ReturnType<typeof refusingSave>);
  expect(await screen.findByText("云盘剩余 60.0 GB，可能放不下全部文件。")).toBeVisible();
  expect(screen.getByRole("button", { name: "保存到网盘" })).toBeEnabled();
});

it("spc_b05_share_page_has_no_shortfall_line_for_an_unknown_folder_size", async () => {
  renderShare([folder], vi.fn() as unknown as ReturnType<typeof refusingSave>);
  expect(await screen.findByRole("option", { name: /旅行照片/ })).toBeVisible();
  expect(screen.queryByText(/可能放不下全部文件/)).toBeNull();
  expect(screen.getByRole("button", { name: "保存到网盘" })).toBeEnabled();
});

it("spc_b06_share_page_rereads_space_once_after_a_refusal", async () => {
  const save = refusingSave();
  const { refreshSpace } = renderShare([huge], save);
  await screen.findByRole("option", { name: /大文件/ });
  await saveSelected();
  await screen.findByText("云盘空间不足，1 项未保存");
  await waitFor(() => expect(refreshSpace).toHaveBeenCalledTimes(1));
});
