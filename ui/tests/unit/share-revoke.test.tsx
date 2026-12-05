import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import { record, sharePort } from "./share-fixture";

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
  fireEvent.click(await screen.findByRole("button", { name: /撤销分享/ }));
  const confirm = within(await screen.findByRole("dialog", { name: "撤销这个分享？" }));
  expect(confirm.getByText("撤销后原链接失效；源文件不受影响。")).toBeVisible();
  expect(confirm.getByText(record.name)).toBeVisible();
  fireEvent.click(await confirm.findByRole("button", { name: "确认撤销" }));
  fireEvent.click(await confirm.findByRole("button", { name: "重新确认" }));
  expect(revoke).toHaveBeenCalledTimes(1);
  fireEvent.click(await confirm.findByRole("button", { name: "确认撤销" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: /撤销分享/ })).toBeNull());
  expect(publishFeedback).toHaveBeenCalledExactlyOnceWith("已撤销分享");
  expect(screen.queryByText("已撤销分享")).toBeNull();
  expect(screen.queryByRole("button", { name: /撤销分享/ })).toBeNull();
  expect(revoke.mock.calls.map(([input]) => input.confirmationToken)).toEqual(["older", "newer"]);
});
