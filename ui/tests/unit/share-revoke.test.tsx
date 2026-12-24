import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import { record, sharePort } from "./share-fixture";

it("LC-18 counts follow the optimistic revoke and its rollback", async () => {
  let reject!: (reason: unknown) => void;
  const revoke = vi.fn(() => new Promise<never>((_, fail) => { reject = fail; }));
  const list = vi.fn().mockResolvedValue({ items: [record], counts: { all: 47, active: 40, expired: 7 }, nextCursor: null });
  const issueConfirmation = vi.fn().mockResolvedValue({ confirmationToken: "token", shareIds: [record.id] });
  const view = render(<div className="mp-content-scroll">
    <SharesPage sessionId="session" port={sharePort({ list, issueConfirmation, revoke })} contentRevision={0}
      onSessionChanged={vi.fn()} />
  </div>);

  fireEvent.click(await screen.findByRole("button", { name: /更多操作 测试文件/ }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "取消分享" }));
  const confirm = within(await screen.findByRole("dialog", { name: "取消 1 个分享？" }));
  fireEvent.click(await confirm.findByRole("button", { name: "取消分享" }));
  expect(screen.queryByRole("button", { name: /更多操作 测试文件/ })).toBeNull();
  expect(screen.getByRole("button", { name: "全部 46" })).toBeVisible();
  expect(screen.getByRole("button", { name: "有效 39" })).toBeVisible();
  expect(screen.getByRole("button", { name: "已过期 7" })).toBeVisible();

  await act(async () => reject({ code: "network", retry: "manual", messageKey: "share.network_error" }));
  expect(screen.getByRole("button", { name: /更多操作 测试文件/ })).toBeVisible();
  expect(screen.getByRole("button", { name: "全部 47" })).toBeVisible();
  expect(screen.getByRole("button", { name: "有效 40" })).toBeVisible();
  const scroll = view.container.firstElementChild!;
  scroll.scrollTop = 300;
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "有效 40" })));
  expect(scroll.scrollTop).toBe(0);
});

it("requires a renewed decision when the previous token is invalidated", async () => {
  const issueConfirmation = vi.fn()
    .mockResolvedValueOnce({ confirmationToken: "older", shareIds: [record.id] })
    .mockResolvedValueOnce({ confirmationToken: "newer", shareIds: [record.id] });
  const revoke = vi.fn().mockRejectedValueOnce({
    code: "confirmation_invalidated", retry: "none", messageKey: "share.confirmation_invalidated",
  }).mockResolvedValueOnce({ results: [{ entryId: record.id, name: record.name, outcome: "succeeded" }] });
  const list = vi.fn().mockResolvedValue({ items: [record], counts: null, nextCursor: null });
  const publishFeedback = vi.fn();
  render(<SharesPage sessionId="session" port={sharePort({ list, issueConfirmation, revoke })} contentRevision={0}
    onSessionChanged={vi.fn()} onPublishFeedback={publishFeedback} />);
  // CONS-R8 (SEL-A06): one verb 取消分享 across entry, dialog and feedback (via the row menu).
  fireEvent.click(await screen.findByRole("button", { name: /更多操作 测试文件/ }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "取消分享" }));
  const confirm = within(await screen.findByRole("dialog", { name: "取消 1 个分享？" }));
  expect(confirm.getByText("取消后原链接失效；源文件不受影响。")).toBeVisible();
  expect(confirm.getByText(record.name)).toBeVisible();
  const first = await confirm.findByRole("button", { name: "取消分享" });
  fireEvent.click(first);
  fireEvent.click(first); // CONS-R7: the dialog closes on the first click, so a repeat cannot double-submit
  await waitFor(() => expect(revoke).toHaveBeenCalledTimes(1));
  // the invalidated token reopens the dialog; the user renews the decision, then confirms again
  const renewed = () => within(screen.getByRole("dialog", { name: "取消 1 个分享？" }));
  await waitFor(() => expect(renewed().getByRole("button", { name: "取消分享" })).toBeEnabled());
  fireEvent.click(renewed().getByRole("button", { name: "取消分享" }));
  await waitFor(() => expect(issueConfirmation).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(renewed().getByRole("button", { name: "取消分享" })).toBeEnabled());
  fireEvent.click(renewed().getByRole("button", { name: "取消分享" }));
  await waitFor(() => expect(revoke).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(screen.queryByRole("button", { name: /更多操作 测试文件/ })).toBeNull());
  expect(publishFeedback).toHaveBeenCalledExactlyOnceWith("已取消分享");
  expect(screen.queryByText("已取消分享")).toBeNull();
  expect(screen.queryByRole("button", { name: /更多操作 测试文件/ })).toBeNull();
  expect(revoke.mock.calls.map(([input]) => input.confirmationToken)).toEqual(["older", "newer"]);
});
