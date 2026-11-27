import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import type { SharePage } from "../../src/features/shares/state/types";
import { detail, record, sharePort } from "./share-fixture";

it("displays the aligned action column and no invented counts; second select opens details", async () => {
  const list = vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null });
  const get = vi.fn().mockResolvedValue(detail);
  render(<SharesPage sessionId="session" port={sharePort({ list, get })} contentRevision={0} onSessionChanged={vi.fn()} />);
  expect((await screen.findAllByRole("columnheader")).map((header) => header.textContent))
    .toEqual(["名称", "浏览", "保存", "关注人数", "分享时间", "分享状态", "大小", "修改时间", "操作"]);
  expect(screen.getByRole("button", { name: "全部" })).toBeVisible();
  expect(screen.queryByRole("button", { name: /全部 \d/ })).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "更多操作" })).not.toBeInTheDocument();
  expect(screen.getAllByRole("cell", { name: "—" })).toHaveLength(4);
  const name = screen.getByRole("button", { name: /测试文件/ });
  fireEvent.click(name);
  expect(get).not.toHaveBeenCalled();
  fireEvent.click(name);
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
