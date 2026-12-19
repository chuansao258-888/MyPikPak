import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { shareEntryVisual } from "../../src/domain/entryVisual";
import { SharesPage } from "../../src/features/shares/SharesPage";
import { record, sharePort } from "./share-fixture";

afterEach(cleanup);

it("uxc_c_share_folder_icon_from_kind", async () => {
  const list = vi.fn().mockResolvedValue({
    items: [
      { ...record, id: "folder", name: "旅行照片", fileCount: 1, entryKind: "folder" },
      { ...record, id: "file", name: "拍摄清单.pdf", fileCount: 1, entryKind: "file" },
      { ...record, id: "legacy", name: "旧数据", fileCount: 2, entryKind: null },
    ],
    counts: null,
    nextCursor: null,
  });
  render(<SharesPage sessionId="session" port={sharePort({ list })} contentRevision={0} onSessionChanged={vi.fn()} />);

  const folder = (await screen.findByRole("button", { name: /^旅行照片/ })).closest(".mp-share-row-name-cell")!;
  expect(folder.querySelector("[data-icon='folder']")).not.toBeNull();
  expect(folder.querySelector(".mp-tile-folder")).not.toBeNull();

  const file = (screen.getByRole("button", { name: /^拍摄清单\.pdf/ })).closest(".mp-share-row-name-cell")!;
  expect(file.querySelector("[data-icon='doc']")).not.toBeNull();

  // Rows without a kind keep the existing count/name inference.
  const legacy = (screen.getByRole("button", { name: /^旧数据/ })).closest(".mp-share-row-name-cell")!;
  expect(legacy.querySelector("[data-icon='folder']")).not.toBeNull();

  expect(shareEntryVisual("旅行照片", 1, "folder").icon).toBe("folder");
  expect(shareEntryVisual("拍摄清单.pdf", 1, "file").icon).toBe("doc");
  // A multi-item share keeps the group visual even though file_kind names a single entry.
  expect(shareEntryVisual("三个文件", 3, "file").icon).toBe("folder");
});