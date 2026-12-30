import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ExternalSharePage } from "../../src/features/shares";
import type { BatchItemResult } from "../../src/domain/drive";
import { sharePort } from "./share-fixture";
import { renderWithSpace } from "./spc-helpers";

const OWN = "这是你自己的分享，文件已在你的云盘中。";

async function saveWith(codes: string[]) {
  const names = codes.map((_, index) => `文件${index}.bin`);
  const results: BatchItemResult[] = codes.map((code, index) => ({ entryId: `f${index}`, name: names[index]!, outcome: "failed", code }));
  renderWithSpace(
    <ExternalSharePage shareCode="DEMO-external" sessionId="session"
      port={sharePort({
        resolve: vi.fn(async () => ({
          status: "ok" as const,
          snapshot: { titleLabel: null, items: names.map((name, index) => ({ id: `f${index}`, kind: "file" as const, name, sizeBytes: 1 })) },
        })),
        save: vi.fn(async () => ({ results, savedCount: 0, targetPathLabel: "全部文件", createdIds: [], landedFolder: null, moveFailed: false })),
      })}
      listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={vi.fn()} onContentRevision={vi.fn()} />,
  );
  const button = await screen.findByRole("button", { name: "保存到网盘" });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
  const picker = within(await screen.findByRole("dialog", { name: "保存到网盘" }));
  fireEvent.click(picker.getByRole("option", { name: "全部文件" }));
  fireEvent.click(picker.getByRole("button", { name: "保存到此处" }));
  await screen.findByText(`失败 ${codes.length} 项`);
}

it("lc140_the_share_page_says_that_it_is_the_own_share", async () => {
  await saveWith(["share_restore_own", "share_restore_own"]);
  expect(screen.getAllByText(OWN)).toHaveLength(1);
  expect(screen.queryByRole("button", { name: "仅重试失败项" })).toBeNull();
});

it("lc140_different_reasons_stand_at_their_names", async () => {
  await saveWith(["share_restore_own", "network_failed"]);
  expect(screen.getByText(OWN).closest("li")).toHaveTextContent("文件0.bin");
  expect(screen.getByText("网络连接失败").closest("li")).toHaveTextContent("文件1.bin");
  expect(screen.getByRole("button", { name: "仅重试失败项" })).toBeEnabled();
});
