import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SegmentedControl } from "../../src/components";
import { toTrashCollectionEntry, type TrashEntry } from "../../src/features/trash";

it("uxc_d_segmented_control_is_a_toggle_button_group", () => {
  const onChange = vi.fn();
  render(
    <SegmentedControl ariaLabel="传输队列" value="download" onChange={onChange}
      options={[
        { value: "download", label: "PC 下载" },
        { value: "upload", label: "本地上传" },
      ]} />,
  );
  const group = screen.getByRole("group", { name: "传输队列" });
  expect(group).toHaveClass("mp-segmented");
  const download = screen.getByRole("button", { name: "PC 下载" });
  const upload = screen.getByRole("button", { name: "本地上传" });
  expect(download).toHaveAttribute("aria-pressed", "true");
  expect(upload).toHaveAttribute("aria-pressed", "false");
  fireEvent.click(upload);
  expect(onChange).toHaveBeenCalledExactlyOnceWith("upload");
});

it("uxc_g_trash_unknown_cells_use_dash_with_unknown_tooltip", () => {
  const now = new Date("2026-11-23T12:00:00+08:00");
  const unknown: TrashEntry = {
    id: "trash-other-null", name: "未同步元信息.bin", kind: "file", category: "other",
    sizeBytes: null, purgeAt: null, originalParentId: null, originalPathLabel: "全部文件",
    retentionLabel: null,
  };
  const unknownEntry = toTrashCollectionEntry(unknown, now, { dashUnknown: true });
  expect(unknownEntry.sizeLabel).toBe("—");
  // LC-42, UI-53: an unknown purge time is always a dash, and its hint says what the dash means.
  expect(unknownEntry.modifiedLabel).toBe("—");
  expect(unknownEntry.sizeTitle).toBe("未知");
  expect(unknownEntry.modifiedTitle).toBe("未知");

  const gridEntry = toTrashCollectionEntry(unknown, now);
  expect(gridEntry.sizeLabel).toBe("未知");
  expect(gridEntry.modifiedLabel).toBe("—");
  expect(gridEntry.sizeTitle).toBeUndefined();
  expect(gridEntry.modifiedTitle).toBe("未知");

  const known = toTrashCollectionEntry({
    ...unknown, sizeBytes: 1024, purgeAt: "2026-11-23T09:12:00+08:00",
  }, now, { dashUnknown: true });
  expect(known.sizeLabel).not.toBe("—");
  expect(known.modifiedLabel).toBe("即将删除");
  expect(known.sizeTitle).toBeUndefined();
  expect(known.modifiedTitle).toBe("将于 2026/11/23 彻底删除");
});
