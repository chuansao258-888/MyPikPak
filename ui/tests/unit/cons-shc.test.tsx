import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import { detail, record, sharePort } from "./share-fixture";
import type { ShareRecord } from "../../src/features/shares/state/types";

// Lane SHC — CONS-R2 (shares table click semantics) and CONS-R13 (revoke confirm shape).

afterEach(cleanup);

const rowB: ShareRecord = { ...record, id: "share-b", name: "行程计划.pdf", entryKind: "file" };
const rowC: ShareRecord = { ...record, id: "share-c", name: "过期素材.zip", status: "expired" };
const records = [record, rowB, rowC];

function renderPage(overrides: Partial<Parameters<typeof sharePort>[0]> = {}) {
  const get = vi.fn().mockResolvedValue(detail);
  render(<SharesPage sessionId="session"
    port={sharePort({ list: vi.fn().mockResolvedValue({ items: records, counts: null, nextCursor: null }), get, ...overrides })}
    contentRevision={0} onSessionChanged={vi.fn()} />);
  return get;
}
const bodyRows = async () => (await screen.findAllByRole("row")).slice(1) as HTMLTableRowElement[];

it("CONS-R2 shares plain click selects one row and does not open details", async () => {
  const get = renderPage();
  const rows = await bodyRows();
  fireEvent.click(rows[0]!);
  expect(screen.queryByRole("dialog", { name: "分享详情" })).toBeNull();
  expect(get).not.toHaveBeenCalled();
  expect(rows[0]!.getAttribute("aria-selected")).toBe("true");
  expect(rows[1]!.getAttribute("aria-selected")).toBe("false");
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
  // A plain click on another row replaces the single selection (not a toggle).
  fireEvent.click(rows[1]!);
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
  expect(rows[0]!.getAttribute("aria-selected")).toBe("false");
  expect(rows[1]!.getAttribute("aria-selected")).toBe("true");
});

it("CONS-R2 shares double-click opens 分享详情", async () => {
  const get = renderPage();
  const rows = await bodyRows();
  // The two implicit plain clicks leave the selection on the double-clicked row.
  fireEvent.click(rows[0]!);
  fireEvent.click(rows[0]!);
  fireEvent.doubleClick(rows[0]!);
  expect(await screen.findByRole("dialog", { name: "分享详情" })).toBeVisible();
  expect(get).toHaveBeenCalledWith({ expectedSessionId: "session", shareId: "share-a" });
  expect(rows[0]!.getAttribute("aria-selected")).toBe("true");
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
  fireEvent.click(within(screen.getByRole("dialog", { name: "分享详情" })).getByRole("button", { name: "关闭" }));

  // Enter on a focused row keeps opening details (CONS-R5).
  rows[1]!.focus();
  fireEvent.keyDown(rows[1]!, { key: "Enter" });
  expect(await screen.findByRole("dialog", { name: "分享详情" })).toBeVisible();
  fireEvent.click(within(screen.getByRole("dialog", { name: "分享详情" })).getByRole("button", { name: "关闭" }));

  // The name is part of the row: a single click selects and never opens details.
  fireEvent.click(rows[2]!.querySelector(".mp-share-row-name")!);
  expect(rows[2]!.getAttribute("aria-selected")).toBe("true");
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
  expect(screen.queryByRole("dialog", { name: "分享详情" })).toBeNull();
});

it("CONS-R2 Ctrl and Shift on share rows toggle and range", async () => {
  const get = renderPage();
  const rows = await bodyRows();
  fireEvent.click(rows[0]!); // plain single-select, anchor row 0
  fireEvent.click(rows[1]!, { ctrlKey: true }); // toggle row 1 in
  expect(screen.getByLabelText("已选 2 项")).toBeVisible();
  fireEvent.click(rows[0]!, { ctrlKey: true }); // toggle the anchor back out
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
  expect(rows[1]!.getAttribute("aria-selected")).toBe("true");
  // Shift extends the range from the anchor (row 0) over row 2 — rows 0..2.
  fireEvent.click(rows[2]!, { shiftKey: true });
  expect(screen.getByLabelText("已选 3 项")).toBeVisible();
  expect(screen.queryByRole("dialog", { name: "分享详情" })).toBeNull();
  expect(get).not.toHaveBeenCalled();
});

it("CONS-R13 revoke confirm uses the danger-tint secondary button", async () => {
  renderPage({
    issueConfirmation: vi.fn().mockResolvedValue({ confirmationToken: "t1", shareIds: [record.id] }),
    revoke: vi.fn().mockResolvedValue({ results: [] }),
  });
  await bodyRows();
  fireEvent.click(await screen.findByRole("button", { name: "更多操作 测试文件.mp4" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "取消分享" }));
  const dialog = await screen.findByRole("dialog", { name: "取消 1 个分享？" });
  const footer = dialog.querySelector(".mp-dialog-footer")!;
  const [keep, confirm] = within(footer as HTMLElement).getAllByRole("button");
  expect(keep!.textContent).toBe("保留");
  expect(keep!.className).toContain("mp-btn--secondary");
  expect(keep!.className).not.toContain("mp-btn--danger-tint");
  expect(confirm!.textContent).toBe("取消分享");
  expect(confirm!.className).toContain("mp-btn--secondary");
  expect(confirm!.className).toContain("mp-btn--danger-tint");
});
