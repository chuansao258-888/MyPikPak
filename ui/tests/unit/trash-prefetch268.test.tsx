import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage, type TrashEntry, type TrashListOutput, type TrashPort } from "../../src/features/trash";

type ListResult = Awaited<ReturnType<TrashPort["list"]>>;

const entry = (id: string, name: string): TrashEntry => ({
  id, name, kind: "file", category: "doc", sizeBytes: null, purgeAt: null,
  originalParentId: null, originalPathLabel: "根目录", retentionLabel: null,
});

const cached = (items: TrashEntry[]): TrashListOutput => ({
  items, nextCursor: null, discoveredTotalCount: items.length, scopeEpoch: 0,
});

const authoritative = (items: TrashEntry[]): ListResult => ({
  items, nextCursor: null, discoveredTotalCount: items.length, scopeEpoch: 1,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flush = () => new Promise((resolve) => window.setTimeout(resolve, 0));

it("trash_prefetch_before_and_after_mount: a cached snapshot paints before mount and queues exactly one silent rediscover", async () => {
  const pending = deferred<ListResult>();
  const list = vi.fn<TrashPort["list"]>().mockReturnValue(pending.promise);
  render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
      prefetchedSnapshot={cached([entry("a", "预读文件A")])}
    />,
  );

  // Rows come from the snapshot synchronously; no loading state is shown.
  expect(screen.getByRole("option", { name: /预读文件A/ })).toBeVisible();
  expect(screen.queryByText("正在读取回收站")).toBeNull();

  await waitFor(() => expect(list).toHaveBeenCalledTimes(1));
  expect(list.mock.calls[0]?.[0]).toMatchObject({ rediscover: true, expectedSessionId: "s" });

  // The single request settles the rows in place; nothing clears or refetches.
  pending.resolve(authoritative([entry("a", "预读文件A"), entry("b", "新文件B")]));
  await screen.findByRole("option", { name: /新文件B/ });
  expect(list).toHaveBeenCalledTimes(1);
  expect(screen.queryByText("正在读取回收站")).toBeNull();
});

it("trash_prefetch_before_and_after_mount: an empty cached snapshot paints the empty state without a loading flash", async () => {
  const pending = deferred<ListResult>();
  const list = vi.fn<TrashPort["list"]>().mockReturnValue(pending.promise);
  render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
      prefetchedSnapshot={cached([])}
    />,
  );

  expect(screen.getByText("回收站为空")).toBeVisible();
  expect(screen.queryByText("正在读取回收站")).toBeNull();
  await waitFor(() => expect(list).toHaveBeenCalledTimes(1));

  pending.resolve(authoritative([]));
  await flush();
  expect(screen.getByText("回收站为空")).toBeVisible();
  expect(list).toHaveBeenCalledTimes(1);
});

it("trash_prefetch_before_and_after_mount: without any cache the page falls back to a single loading read", async () => {
  const pending = deferred<ListResult>();
  const list = vi.fn<TrashPort["list"]>().mockReturnValue(pending.promise);
  render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
    />,
  );

  await screen.findByText("正在读取回收站");
  expect(list).toHaveBeenCalledTimes(1);

  pending.resolve(authoritative([entry("a", "文件A")]));
  await screen.findByRole("option", { name: /文件A/ });
  expect(screen.queryByText("正在读取回收站")).toBeNull();
  expect(list).toHaveBeenCalledTimes(1);
});

it("trash_prefetch_before_and_after_mount: a failed silent rediscover keeps the cached rows and shows no error", async () => {
  const pending = deferred<ListResult>();
  const list = vi.fn<TrashPort["list"]>().mockReturnValue(pending.promise);
  render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
      prefetchedSnapshot={cached([entry("a", "预读文件A")])}
    />,
  );

  await waitFor(() => expect(list).toHaveBeenCalledTimes(1));
  // The refresh button is disabled while the silent revalidation is in flight.
  expect(screen.getByRole("button", { name: "刷新" })).toBeDisabled();
  pending.reject({ code: "network", retry: "manual" });

  // Settled: rows survive, no error UI, no clearing reload.
  await waitFor(() => expect(screen.getByRole("button", { name: "刷新" })).toBeEnabled());
  expect(screen.getByRole("option", { name: /预读文件A/ })).toBeVisible();
  expect(screen.queryByText("暂时无法读取回收站")).toBeNull();
  expect(screen.queryByText("正在读取回收站")).toBeNull();
  expect(list).toHaveBeenCalledTimes(1);
});

it("trash_prefetch_before_and_after_mount: an uncached first failure stays a retryable error", async () => {
  const pending = deferred<ListResult>();
  const list = vi.fn<TrashPort["list"]>().mockReturnValueOnce(pending.promise);
  render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
    />,
  );

  await screen.findByText("正在读取回收站");
  pending.reject({ code: "network", retry: "manual" });

  await screen.findByText("暂时无法读取回收站");
  expect(screen.queryByRole("option")).toBeNull();

  const retry = screen.getByRole("button", { name: "重试" });
  list.mockReturnValue(Promise.resolve(authoritative([entry("a", "文件A")])));
  fireEvent.click(retry);
  await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
  await screen.findByRole("option", { name: /文件A/ });
});

it("trash_prefetch_before_and_after_mount: a late prefetch never clears or replaces authoritative rows", async () => {
  const list = vi.fn<TrashPort["list"]>().mockResolvedValue(authoritative([entry("a", "权威文件A")]));
  const { rerender } = render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
      prefetchedSnapshot={null}
    />,
  );
  await screen.findByRole("option", { name: /权威文件A/ });
  expect(list).toHaveBeenCalledTimes(1);

  rerender(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
      prefetchedSnapshot={cached([entry("late", "迟到预读L")])}
    />,
  );
  await flush();
  expect(screen.getByRole("option", { name: /权威文件A/ })).toBeVisible();
  expect(screen.queryByRole("option", { name: /迟到预读L/ })).toBeNull();
  expect(list).toHaveBeenCalledTimes(1);
});

it("trash_prefetch_before_and_after_mount: re-entry and a second mount each issue exactly one in-place request", async () => {
  const first = deferred<ListResult>();
  const list = vi.fn<TrashPort["list"]>().mockReturnValue(first.promise);
  const trashPort: TrashPort = { list, issueConfirmation: vi.fn(), empty: vi.fn() };
  const prefetched = cached([entry("a", "预读文件A")]);
  const { rerender, unmount } = render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={trashPort} onSessionChanged={vi.fn()} prefetchedSnapshot={prefetched}
    />,
  );
  first.resolve(authoritative([entry("a", "预读文件A")]));
  await screen.findByRole("option", { name: /预读文件A/ });
  expect(list).toHaveBeenCalledTimes(1);

  // TRH-B01: hiding and re-activating re-requests page 1 in place.
  const second = deferred<ListResult>();
  list.mockReturnValue(second.promise);
  rerender(
    <TrashPage
      sessionId="s" active={false} refreshSignal={0}
      trashPort={trashPort} onSessionChanged={vi.fn()} prefetchedSnapshot={prefetched}
    />,
  );
  rerender(
    <TrashPage
      sessionId="s" active refreshSignal={1}
      trashPort={trashPort} onSessionChanged={vi.fn()} prefetchedSnapshot={prefetched}
    />,
  );
  await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
  expect(list.mock.calls[1]?.[0]).toMatchObject({ rediscover: true });
  expect(screen.getByRole("option", { name: /预读文件A/ })).toBeVisible();
  expect(screen.queryByText("正在读取回收站")).toBeNull();
  second.resolve(authoritative([entry("b", "新文件B")]));
  await screen.findByRole("option", { name: /新文件B/ });
  expect(list).toHaveBeenCalledTimes(2);

  // A fresh mount with the same cached prefetch paints rows at once and
  // requests exactly once (no loading flash, no retry-initial clearing).
  unmount();
  const third = deferred<ListResult>();
  const listAgain = vi.fn<TrashPort["list"]>().mockReturnValue(third.promise);
  render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list: listAgain, issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
      prefetchedSnapshot={prefetched}
    />,
  );
  expect(screen.getByRole("option", { name: /预读文件A/ })).toBeVisible();
  expect(screen.queryByText("正在读取回收站")).toBeNull();
  await waitFor(() => expect(listAgain).toHaveBeenCalledTimes(1));
  expect(listAgain.mock.calls[0]?.[0]).toMatchObject({ rediscover: true });
  third.resolve(authoritative([entry("a", "预读文件A")]));
  await flush();
  expect(listAgain).toHaveBeenCalledTimes(1);
});

it("UI-51 the trash says that it reads the trash, not a folder", async () => {
  render(
    <TrashPage
      sessionId="s" active refreshSignal={0}
      trashPort={{ list: () => new Promise(() => undefined), issueConfirmation: vi.fn(), empty: vi.fn() }}
      onSessionChanged={vi.fn()}
    />,
  );

  expect(await screen.findByText("正在读取回收站")).toBeVisible();
  expect(screen.queryByText("正在读取目录")).toBeNull();
});
