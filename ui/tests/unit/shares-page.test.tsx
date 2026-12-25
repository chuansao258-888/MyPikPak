import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import type { SharePage } from "../../src/features/shares/state/types";
import { detail, record, sharePort } from "./share-fixture";
import { addStylesheets } from "./stylesheet-helpers";

it("displays the aligned action column and no invented counts; a row double-click opens details", async () => {
  const list = vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null });
  const get = vi.fn().mockResolvedValue(detail);
  render(<SharesPage sessionId="session" port={sharePort({ list, get })} contentRevision={0} onSessionChanged={vi.fn()} />);
  expect((await screen.findAllByRole("columnheader")).map((header) => header.textContent))
    .toEqual(["名称", "浏览", "转存", "关注人数", "大小", "修改时间", "分享状态", "操作"]);
  expect(screen.getByRole("button", { name: "全部" })).toBeVisible();
  expect(screen.queryByRole("button", { name: /全部 \d/ })).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "更多操作" })).not.toBeInTheDocument();
  expect(screen.getAllByRole("cell", { name: "—" })).toHaveLength(3);
  const row = (await screen.findAllByRole("row"))[1]!;
  // CONS-R2 (supersedes the old click-opens-details assertion): double-click opens details.
  fireEvent.doubleClick(row);
  expect(await screen.findByRole("dialog", { name: "分享详情" })).toBeVisible();
  expect(get).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "session", shareId: "share-a" });
});

it("starts one append per cursor and stops after a repeated cursor", async () => {
  let resolveAppend!: (value: SharePage) => void;
  const append = new Promise<SharePage>((resolve) => { resolveAppend = resolve; });
  const list = vi.fn()
    .mockResolvedValueOnce({ items: [record], counts: { all: 10, active: 3, expired: 2 }, nextCursor: "second" })
    .mockReturnValueOnce(append);
  render(<SharesPage sessionId="session" port={sharePort({ list })} contentRevision={0} onSessionChanged={vi.fn()} />);
  const chips = screen.getByRole("group", { name: "分享状态筛选" });
  expect(await within(chips).findByRole("button", { name: "全部 10" })).toBeVisible();
  const loader = screen.getByRole("button", { name: "加载更多分享" });
  fireEvent.focus(loader);
  fireEvent.click(loader);
  expect(list).toHaveBeenCalledTimes(2);
  await act(async () => { resolveAppend({ items: [record], counts: null, nextCursor: "second" }); });
  expect(await screen.findByText("已停止加载重复的分享分页。")).toBeVisible();
  expect(list).toHaveBeenCalledTimes(2);
});

it("UI-66 a notice under the table keeps the distance of the shared notice", async () => {
  const removeStyles = addStylesheets("components/styles/components/notice-card.css", "features/shares/shares.css");
  const list = vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: "second" });
  render(<SharesPage sessionId="session" port={sharePort({ list })} contentRevision={0} onSessionChanged={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "加载更多分享" }));
  const notice = (await screen.findByText("已停止加载重复的分享分页。")).closest(".mp-inline-notice")!;
  const gap = (element: Element) => getComputedStyle(element).marginBottom;
  expect(gap(screen.getByRole("table").parentElement!)).toBe(gap(notice));
  expect(gap(notice)).toBe("12px");
  removeStyles();
});
