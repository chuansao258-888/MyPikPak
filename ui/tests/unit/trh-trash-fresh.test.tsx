import { render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage, type TrashPort } from "../../src/features/trash";
import type { TrashEntry } from "../../src/features/trash";

const entry = (id: string, name: string): TrashEntry => ({
  id, name, kind: "file", category: "doc", sizeBytes: null, deletedAt: null,
  originalParentId: null, originalPathLabel: "根目录", retentionLabel: null,
});

it("fb_1a_no_item_count_under_titles; TRH-B03 empty enabled whenever rows are visible", async () => {
  const list: TrashPort["list"] = async () => ({
    items: [entry("a", "文档.pdf")],
    nextCursor: null,
    discoveredTotalCount: 0,
    scopeEpoch: 3,
  });
  render(
    <TrashPage
      sessionId="s"
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
    />,
  );
  await screen.findByRole("option", { name: /文档.pdf/ });
  expect(document.querySelector(".mp-page-meta")).toBeNull();
  expect(screen.getByRole("button", { name: "清空回收站" })).toBeEnabled();
});

it("TRH-B01 re-entry keeps rows and replaces them with page 1", async () => {
  let releaseRefresh: (value: Awaited<ReturnType<TrashPort["list"]>>) => void = () => undefined;
  const refreshInFlight = new Promise<Awaited<ReturnType<TrashPort["list"]>>>((resolve) => {
    releaseRefresh = resolve;
  });
  const list = vi.fn<TrashPort["list"]>()
    .mockResolvedValueOnce({
      items: [entry("a", "旧文件A")], nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
    })
    .mockReturnValueOnce(refreshInFlight);
  const { rerender } = render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
    />,
  );
  await screen.findByRole("option", { name: /旧文件A/ });
  expect(list).toHaveBeenCalledTimes(1);

  rerender(
    <TrashPage
      sessionId="s" active={false} refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
    />,
  );
  rerender(
    <TrashPage
      sessionId="s" active refreshSignal={1}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
    />,
  );

  // The re-entry refresh is in flight: old rows stay, no loading state.
  await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
  expect(list.mock.calls[1]?.[0]).toMatchObject({ rediscover: true });
  expect(screen.getByRole("option", { name: /旧文件A/ })).toBeVisible();
  expect(screen.queryByText("正在读取目录")).toBeNull();

  // The answer replaces the rows in place.
  releaseRefresh({
    items: [entry("b", "新文件B")], nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 1,
  });
  await screen.findByRole("option", { name: /新文件B/ });
  expect(screen.queryByRole("option", { name: /旧文件A/ })).toBeNull();
});
