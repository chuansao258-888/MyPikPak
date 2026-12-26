import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import { formatListTime } from "../../src/domain/format";
import { shareStatusLabel } from "../../src/features/shares/state/shareStatus";
import type { ShareDetail, ShareRecord, ShareStatus } from "../../src/features/shares/state/types";
import { detail, record, sharePort } from "./share-fixture";

afterEach(cleanup);

const labels: Record<ShareStatus, string> = {
  active: "永久有效",
  expired: "分享已过期",
  deleted: "文件已被删除",
  revoked: "已取消分享",
  auditing: "审核中",
  sensitiveResource: "该分享可能涉及有害或极端内容，无法访问",
  sensitiveWord: "分享内容包含敏感信息",
  maxRestoreCount: "分享转存次数已达上限",
  notFound: "分享不存在",
  prohibited: "该分享已被禁止访问",
};

const allStatuses = Object.keys(labels) as ShareStatus[];

function makeRecord(status: ShareStatus, index: number): ShareRecord {
  return {
    ...record,
    id: `share-${status}`,
    name: `样例-${status}.mp4`,
    status,
    expirationDisplayLabel: status === "active" ? "永久有效" : null,
    statusLabel: null,
    createdAt: "2026-11-23T00:00:00Z",
    modifiedAt: index % 2 === 0 ? "2026-11-24T00:00:00Z" : null,
  };
}

function renderList(items: ShareRecord[], overrides: Parameters<typeof sharePort>[0] = {}) {
  const list = vi.fn().mockResolvedValue({ items, counts: null, nextCursor: null });
  const utils = render(
    <SharesPage sessionId="session" port={sharePort({ list, ...overrides })} contentRevision={0}
      onSessionChanged={vi.fn()} now={() => new Date("2026-11-25T12:00:00Z")} />,
  );
  return { list, ...utils };
}

it("shares_parity_menu_actions_per_status: copy link only for active, 取消分享 for every status", async () => {
  const items = allStatuses.map(makeRecord);
  renderList(items, { get: vi.fn().mockResolvedValue(detail), issueConfirmation: vi.fn(), revoke: vi.fn() });
  const rows = (await screen.findAllByRole("row")).slice(1);

  for (const [index, status] of allStatuses.entries()) {
    const row = rows[index]!;
    expect(within(row).getByText(labels[status], { exact: false })).toBeInTheDocument();
    const trigger = within(row).getByRole("button", { name: `更多操作 样例-${status}.mp4` });
    fireEvent.click(trigger);
    const menu = await screen.findByRole("menu", { name: "分享操作" });
    expect(within(menu).getByRole("menuitem", { name: "取消分享" })).toBeEnabled();
    if (status === "active") {
      expect(within(menu).getByRole("menuitem", { name: "复制链接" })).toBeEnabled();
    } else {
      expect(within(menu).queryByRole("menuitem", { name: "复制链接" })).toBeNull();
    }
    fireEvent.keyDown(menu, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  }
  // The trailing trigger never revokes directly.
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("shares_parity_batch_copy_disabled_without_active_and_revoke_enabled_for_invalid_rows", async () => {
  const active = makeRecord("active", 0);
  const deleted = makeRecord("deleted", 1);
  const expired = makeRecord("expired", 2);
  const get = vi.fn().mockResolvedValue({ ...detail, shareUrl: "https://example.invalid/active" });
  const copyLink = vi.fn().mockResolvedValue({ copied: true });
  renderList([active, deleted, expired], {
    get,
    copyLink,
    issueConfirmation: vi.fn().mockResolvedValue({ confirmationToken: "t1", shareIds: [] }),
    revoke: vi.fn(),
  });
  const rows = (await screen.findAllByRole("row")).slice(1);
  fireEvent.click(within(rows[1]!).getByRole("checkbox"));
  fireEvent.click(within(rows[2]!).getByRole("checkbox"));
  expect(screen.getByLabelText("已选 2 项")).toBeVisible();

  const header = document.querySelector<HTMLElement>(".mp-content-title-row")!;
  expect(within(header).getByRole("button", { name: "复制链接" })).toBeDisabled();
  expect(within(header).getByRole("button", { name: "取消分享" })).toBeEnabled();
  const bar = document.querySelector<HTMLElement>(".mp-selection-bar")!;
  expect(within(bar).getByRole("button", { name: "复制链接" })).toBeDisabled();
  expect(within(bar).getByRole("button", { name: "取消分享" })).toBeEnabled();

  // Add the active row: batch copy now targets only the active link.
  fireEvent.click(within(rows[0]!).getByRole("checkbox"));
  expect(within(bar).getByRole("button", { name: "复制链接" })).toBeEnabled();
  fireEvent.click(within(header).getByRole("button", { name: "复制链接" }));
  await waitFor(() => expect(copyLink).toHaveBeenCalledTimes(1));
  expect(get).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "session", shareId: active.id });
  expect(copyLink.mock.calls[0]![0].shareUrl).toBe("https://example.invalid/active");
});

it("shares_parity_status_labels_prefer_server_text_and_keep_active_formula", async () => {
  const deleted: ShareRecord = { ...makeRecord("deleted", 0), statusLabel: "  Files Deleted  " };
  const active: ShareRecord = { ...record, id: "active-day", name: "四天.mp4", expirationDisplayLabel: "4天后过期" };
  expect(shareStatusLabel(deleted)).toBe(labels.deleted);
  expect(shareStatusLabel({ ...deleted, statusLabel: "  " })).toBe(labels.deleted);
  expect(shareStatusLabel(active)).toBe("4天后过期");
  renderList([deleted, active]);
  expect(await screen.findByText(labels.deleted, { exact: true })).toBeVisible();
  expect(screen.getByText("4天后过期", { exact: true })).toBeVisible();
});

it("lc72_known_share_statuses_use_chinese_labels_and_server_text_only_for_unknown", async () => {
  const englishServerText: Partial<Record<ShareStatus, string>> = {
    deleted: "Files Deleted",
    expired: "Share Expired",
  };
  for (const status of allStatuses) {
    if (status === "active") continue;
    const item: ShareRecord = {
      ...makeRecord(status, 0),
      statusLabel: englishServerText[status] ?? `Server ${status}`,
    };
    expect(shareStatusLabel(item)).toBe(labels[status]);
  }
  const unknown = {
    ...makeRecord("deleted", 0),
    id: "share-unknown",
    status: "futureServerStatus" as unknown as ShareStatus,
    statusLabel: "  Future Status  ",
  };
  expect(shareStatusLabel(unknown)).toBe("Future Status");
  expect(shareStatusLabel({ ...unknown, statusLabel: "  " })).toBe("");
  renderList([
    { ...makeRecord("deleted", 0), statusLabel: "Files Deleted" },
    { ...makeRecord("expired", 1), statusLabel: "Share Expired" },
    unknown,
  ]);
  expect(await screen.findByText(labels.deleted, { exact: true })).toBeVisible();
  expect(screen.getByText(labels.expired, { exact: true })).toBeVisible();
  expect(screen.getByText("Future Status", { exact: true })).toBeVisible();
  expect(screen.queryByText("Files Deleted")).toBeNull();
  expect(screen.queryByText("Share Expired")).toBeNull();
});

it("shares_parity_column_template: shared header/cell alignment, inner truncation, modified time fallback", async () => {
  const withModified: ShareRecord = {
    ...makeRecord("active", 0),
    modifiedAt: "2026-11-24T08:00:00Z",
    createdAt: "2026-11-23T08:00:00Z",
  };
  const fallbackCreated = makeRecord("expired", 1);
  renderList([withModified, fallbackCreated]);
  await screen.findByText("样例-active.mp4");
  const headers = screen.getAllByRole("columnheader");
  expect(headers.map((header) => header.textContent)).toEqual([
    "名称", "浏览", "转存", "关注人数", "大小", "修改时间", "分享状态", "操作",
  ]);
  const rows = (await screen.findAllByRole("row")).slice(1);
  for (const row of rows) {
    const cells = within(row).getAllByRole("cell");
    expect(cells).toHaveLength(headers.length);
    for (let index = 0; index < headers.length; index += 1) {
      const headerAlignment = headers[index]!.className.match(/mp-share-table-align--(start|end|center)/)![0];
      expect(cells[index]!.className).toContain(headerAlignment);
      expect(cells[index]!.className).not.toContain("mp-text-truncate");
    }
  }
  // Text columns truncate inside an inner element.
  for (const index of [1, 2, 3, 4, 5, 6]) {
    expect(within(rows[0]!).getAllByRole("cell")[index]!.querySelector(".mp-text-truncate")).not.toBeNull();
  }
  const now = new Date("2026-11-25T12:00:00Z").getTime();
  const modifiedCell = within(rows[0]!).getAllByRole("cell")[5]!;
  expect(modifiedCell).toHaveTextContent(formatListTime(Date.parse(withModified.modifiedAt!), now));
  const fallbackCell = within(rows[1]!).getAllByRole("cell")[5]!;
  expect(fallbackCell).toHaveTextContent(formatListTime(Date.parse(fallbackCreated.createdAt!), now));
});

it("shares_parity_optimistic_revoke_success_and_failure_t3_notice", async () => {
  let resolveRevoke!: (value: { results: { entryId: string; name: string; outcome: "succeeded" }[] }) => void;
  let rejectRevoke!: (reason: unknown) => void;
  const revoke = vi.fn()
    .mockReturnValueOnce(new Promise((resolve) => { resolveRevoke = resolve; }))
    .mockReturnValueOnce(new Promise((_resolve, reject) => { rejectRevoke = reject; }));
  const publishFeedback = vi.fn();
  const items = [makeRecord("deleted", 0), makeRecord("expired", 1)];
  render(
    <SharesPage sessionId="session" port={sharePort({
      list: vi.fn().mockResolvedValue({ items, counts: null, nextCursor: null }),
      issueConfirmation: vi.fn().mockResolvedValue({ confirmationToken: "t1", shareIds: items.map((item) => item.id) }),
      revoke,
    })} contentRevision={0} onSessionChanged={vi.fn()} onPublishFeedback={publishFeedback} />,
  );
  const openConfirm = async (name: string) => {
    fireEvent.click(await screen.findByRole("button", { name: `更多操作 ${name}` }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "取消分享" }));
    return await screen.findByRole("dialog", { name: "取消 1 个分享？" });
  };

  // Success is optimistic: the row leaves in the same frame before the port answers.
  let dialog = await openConfirm(items[0]!.name);
  fireEvent.click(within(dialog).getByRole("button", { name: "取消分享" }));
  expect(revoke).toHaveBeenCalledTimes(1);
  expect(screen.queryByText(items[0]!.name)).toBeNull();
  await act(async () => {
    resolveRevoke({ results: [{ entryId: items[0]!.id, name: items[0]!.name, outcome: "succeeded" }] });
  });
  await waitFor(() => expect(publishFeedback).toHaveBeenCalledWith("已取消分享"));
  expect(screen.queryByText(items[0]!.name)).toBeNull();

  // Failure restores the row and reports through the T3 notice.
  dialog = await openConfirm(items[1]!.name);
  fireEvent.click(within(dialog).getByRole("button", { name: "取消分享" }));
  expect(screen.queryByText(items[1]!.name)).toBeNull();
  await act(async () => {
    rejectRevoke({ code: "network_failed", retry: "none", messageKey: "share.mutation_failed" });
  });
  expect(await screen.findByText("分享操作未完成，请重试。")).toBeVisible();
  expect(screen.getByText(items[1]!.name)).toBeVisible();
  expect(screen.getByRole("button", { name: `更多操作 ${items[1]!.name}` })).toBeEnabled();
});

it("shares_parity_invalid_detail_hides_copy_but_keeps_revoke_and_skips_blocking_spinner", async () => {
  const deleted = makeRecord("deleted", 0);
  let resolveGet!: (value: ShareDetail) => void;
  const get = vi.fn().mockReturnValue(new Promise<ShareDetail>((resolve) => { resolveGet = resolve; }));
  renderList([deleted], { get, issueConfirmation: vi.fn(), revoke: vi.fn() });
  const row = (await screen.findAllByRole("row"))[1]!;
  fireEvent.doubleClick(row);
  const dialog = await screen.findByRole("dialog", { name: "分享详情" });
  // The list row paints immediately: no blocking spinner.
  expect(within(dialog).queryByText("正在读取分享详情…")).toBeNull();
  expect(within(dialog).getByText(deleted.name)).toBeVisible();
  await act(async () => {
    resolveGet({ record: deleted, shareUrl: "https://example.invalid/deleted", passcode: "1234" });
  });
  expect(within(dialog).getByRole("button", { name: "取消分享" })).toBeVisible();
  expect(within(dialog).queryByRole("button", { name: "复制链接" })).toBeNull();
  expect(within(dialog).queryByRole("button", { name: "复制密码" })).toBeNull();
  expect(within(dialog).queryByRole("button", { name: /复制链接和密码/ })).toBeNull();
});
