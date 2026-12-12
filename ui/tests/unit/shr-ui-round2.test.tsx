import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import type { ShareDetail, ShareRecord } from "../../src/features/shares/state/types";
import { detail, record, sharePort } from "./share-fixture";

afterEach(cleanup);

async function renderListWithDetail(port: ReturnType<typeof sharePort>) {
  render(<SharesPage sessionId="session" port={port} contentRevision={0} onSessionChanged={vi.fn()} />);
  // CONS-R2: table rows open 分享详情 on double-click, not on a plain click.
  fireEvent.doubleClick((await screen.findAllByRole("row"))[1]!);
  return await screen.findByRole("dialog", { name: "分享详情" });
}

it("shr_ui_r4_link_not_rtl", async () => {
  const detailWithPasscode: ShareDetail = { ...detail, passcode: "4k9x" };
  const dialog = await renderListWithDetail(sharePort({
    list: vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null }),
    get: vi.fn().mockResolvedValue(detailWithPasscode),
  }));
  const link = within(dialog).getByText(detail.shareUrl);
  expect(link.getAttribute("title")).toBe(detail.shareUrl);
  expect(link.tagName).not.toBe("INPUT");
  expect(dialog.querySelector('[dir="rtl"]')).toBeNull();
  expect(dialog.querySelector('[dir]')).toBeNull();
});

it("shr_ui_r4_expiry_saves_on_pick", async () => {
  const updated: ShareRecord = { ...record, expirationDisplayLabel: "14 天后过期" };
  const update = vi.fn().mockResolvedValue({ record: updated });
  const dialog = await renderListWithDetail(sharePort({
    list: vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null }),
    get: vi.fn().mockResolvedValue(detail),
    update,
  }));
  expect(screen.queryByRole("button", { name: "保存有效期" })).toBeNull();
  fireEvent.click(within(dialog).getByRole("button", { name: "修改" }));
  const picker = within(dialog).getByRole("combobox", { name: "有效期" });
  fireEvent.click(picker);
  fireEvent.click(await screen.findByRole("option", { name: "14天", hidden: false }));
  await waitFor(() => expect(update).toHaveBeenCalledTimes(1));
  expect(update.mock.calls[0]![0]).toEqual({
    shareId: "share-a", expiration: { kind: "preset", days: "fourteen" },
    expectedSessionId: "session", requestId: expect.any(String),
  });
  expect(await screen.findByText("已更新有效期")).toBeVisible();
  expect(within(dialog).queryByRole("combobox", { name: "有效期" })).toBeNull();
  expect(within(dialog).getByRole("button", { name: "修改" })).toBeVisible();
});

it("shr_ui_r5_footer_order", async () => {
  const detailWithPasscode: ShareDetail = { ...detail, passcode: "4k9x" };
  const dialog = await renderListWithDetail(sharePort({
    list: vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null }),
    get: vi.fn().mockResolvedValue(detailWithPasscode),
    issueConfirmation: vi.fn(), revoke: vi.fn(),
  }));
  expect(dialog.querySelector(".mp-detail-close")).toBeNull();
  const footer = dialog.querySelector(".mp-dialog-footer")!;
  const buttons = within(footer as HTMLElement).getAllByRole("button");
  expect(buttons.map((button) => button.textContent)).toEqual(["取消分享", "关闭", "复制链接和密码"]);
  expect(buttons[0]!.className).toContain("mp-btn--secondary");
  expect(buttons[0]!.className).toContain("mp-btn--danger-tint");
  expect(buttons[2]!.className).toContain("mp-btn--primary");

  cleanup();
  const plainDialog = await renderListWithDetail(sharePort({
    list: vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null }),
    get: vi.fn().mockResolvedValue(detail),
    issueConfirmation: vi.fn(), revoke: vi.fn(),
  }));
  const plainButtons = within(plainDialog.querySelector(".mp-dialog-footer")! as HTMLElement).getAllByRole("button");
  expect(plainButtons.map((button) => button.textContent)).toEqual(["取消分享", "关闭", "复制链接"]);
});

it("shr_ui_r6_batch_copy_and_revoke", async () => {
  const recordA: ShareRecord = { ...record, id: "share-a", name: "批量甲.mp4" };
  const recordB: ShareRecord = { ...record, id: "share-b", name: "批量乙.zip" };
  const get = vi.fn(({ shareId }: { shareId: string }) => Promise.resolve(shareId === "share-a"
    ? { record: recordA, shareUrl: "https://example.invalid/A", passcode: "1234" }
    : { record: recordB, shareUrl: "https://example.invalid/B", passcode: null }));
  const copyLink = vi.fn().mockResolvedValue({ copied: true });
  const issueConfirmation = vi.fn().mockResolvedValue({ confirmationToken: "token-2", shareIds: ["share-a", "share-b"] });
  const revoke = vi.fn().mockResolvedValue({ results: [
    { entryId: "share-a", name: recordA.name, outcome: "succeeded" },
    { entryId: "share-b", name: recordB.name, outcome: "succeeded" },
  ] });
  render(<SharesPage sessionId="session"
    port={sharePort({
      list: vi.fn().mockResolvedValue({ items: [recordA, recordB], counts: null, nextCursor: null }),
      get, copyLink, issueConfirmation, revoke,
    })}
    contentRevision={0} onSessionChanged={vi.fn()} />);
  const rows = await screen.findAllByRole("row");
  fireEvent.click(within(rows[1]!).getByRole("checkbox", { name: /批量甲/ }));
  fireEvent.click(within(rows[2]!).getByRole("checkbox", { name: /批量乙/ }));
  expect(screen.getByLabelText("已选 2 项")).toBeVisible();

  fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!).getByRole("button", { name: "复制链接" }));
  await waitFor(() => expect(copyLink).toHaveBeenCalledTimes(1));
  const copyInput = copyLink.mock.calls[0]![0];
  expect(copyInput.shareUrl.split("\n")).toEqual(["https://example.invalid/A 密码:1234", "https://example.invalid/B"]);
  expect(copyInput.passcode).toBeNull();

  fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!).getByRole("button", { name: "取消分享" }));
  // CONS-R8 (SEL-A06): the dialog title names the count and object; the confirm button repeats the verb.
  const confirm = await screen.findByRole("dialog", { name: "取消 2 个分享？" });
  expect(issueConfirmation).toHaveBeenCalledWith({ expectedSessionId: "session", shareIds: ["share-a", "share-b"] });
  fireEvent.click(within(confirm).getByRole("button", { name: "取消分享" }));
  await waitFor(() => expect(revoke).toHaveBeenCalledTimes(1));
  expect(revoke.mock.calls[0]![0].confirmationToken).toBe("token-2");
  expect(await screen.findByText("已取消分享")).toBeVisible();
  expect(screen.queryByText("批量甲.mp4")).toBeNull();
  expect(screen.queryByText("批量乙.zip")).toBeNull();
});

it("shr_ui_r8_no_load_more_without_cursor", async () => {
  const list = vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null });
  render(<SharesPage sessionId="session" port={sharePort({ list })} contentRevision={0} onSessionChanged={vi.fn()} />);
  expect(await screen.findByText("测试文件.mp4")).toBeVisible();
  expect(screen.queryByText("正在加载更多…")).toBeNull();
  cleanup();

  let resolveAppend!: (value: { items: ShareRecord[]; counts: null; nextCursor: string | null }) => void;
  const append = new Promise<{ items: ShareRecord[]; counts: null; nextCursor: string | null }>((resolve) => { resolveAppend = resolve; });
  const paged = vi.fn()
    .mockResolvedValueOnce({ items: [record], counts: null, nextCursor: "second" })
    .mockReturnValueOnce(append);
  render(<SharesPage sessionId="session" port={sharePort({ list: paged })} contentRevision={0} onSessionChanged={vi.fn()} />);
  expect(await screen.findByText("测试文件.mp4")).toBeVisible();
  expect(screen.queryByText("正在加载更多…")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "加载更多分享" }));
  expect(screen.getByText("正在加载更多…")).toBeVisible();
  await act(async () => { resolveAppend({ items: [{ ...record, id: "share-b" }], counts: null, nextCursor: null }); });
  await waitFor(() => expect(screen.queryByText("正在加载更多…")).toBeNull());
});
