import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FilesPage, type BatchItemResult, type DriveEntry, type DrivePort } from "../../src/features/files";

const items: DriveEntry[] = ["a", "b"].map((id) => ({
  id, name: id, kind: "file", category: "doc", sizeBytes: null, modifiedAt: null, starred: false,
}));

it("retries only failures with a fresh request and retains an unresolved receipt", async () => {
  const unknown: BatchItemResult = { entryId: "b", name: "b", outcome: "unknown", operationId: "s:1" };
  const setStarred = vi.fn<NonNullable<DrivePort["setStarred"]>>()
    .mockResolvedValueOnce([{ entryId: "a", name: "a", outcome: "failed" }, unknown])
    .mockResolvedValueOnce([{ entryId: "a", name: "a", outcome: "succeeded" }]);
  const reconcileMutation = vi.fn<NonNullable<DrivePort["reconcileMutation"]>>()
    .mockResolvedValue({ status: "unresolved", results: [unknown] });
  render(<FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()}
    drivePort={{ listDirectory: async () => ({ items, nextCursor: null }), setStarred, reconcileMutation }} />);
  const [a, b] = await screen.findAllByRole("option");
  fireEvent.click(a!);
  fireEvent.click(b!, { ctrlKey: true });
  fireEvent.click(screen.getByRole("button", { name: "加星标" }));
  fireEvent.click(await screen.findByRole("button", { name: "仅重试失败项" }));
  await screen.findByText("成功 1 项");
  expect(setStarred.mock.calls.map(([call]) => call.entryIds)).toEqual([["a", "b"], ["a"]]);
  expect(setStarred.mock.calls[0]?.[0].requestId).not.toBe(setStarred.mock.calls[1]?.[0].requestId);
  fireEvent.click(screen.getByRole("button", { name: "重新核对" }));
  expect(reconcileMutation).toHaveBeenCalledExactlyOnceWith({ mutationReceiptId: "s:1", expectedSessionId: "s" });
  // The answer has a card of its own, so the text of the earlier card leaves the page meanwhile.
  await waitFor(() => expect(screen.getByText("结果未知 1 项")).toBeVisible());
  expect(setStarred).toHaveBeenCalledTimes(2);
});
