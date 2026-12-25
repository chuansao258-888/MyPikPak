// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import type { SharePage, ShareRecord } from "../../src/features/shares/state/types";
import { sharePort } from "./share-fixture";

afterEach(cleanup);

function makeShare(id: string, name: string, overrides: Partial<ShareRecord> = {}): ShareRecord {
  return {
    id,
    name,
    status: "active",
    expirationDisplayLabel: "永久有效",
    createdAt: "2026-11-23T00:00:00Z",
    modifiedAt: null,
    sizeBytes: 1024,
    viewCount: 1,
    saveCount: 0,
    followerCount: 0,
    fileCount: 1,
    entryKind: "file",
    ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("SharesPage keep-alive and silent refresh", () => {
  it("shows cached rows synchronously on re-activation without loading text and calls list once more", async () => {
    const secondRefresh = deferred<SharePage>();
    const list = vi
      .fn()
      .mockResolvedValueOnce({
        items: [makeShare("s-1", "缓存分享.mp4")],
        counts: { all: 1, active: 1, expired: 0 },
        nextCursor: null,
      })
      .mockReturnValueOnce(secondRefresh.promise);

    const port = sharePort({ list });
    const view = render(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    expect(await screen.findByText("缓存分享.mp4")).toBeVisible();
    expect(list).toHaveBeenCalledTimes(1);

    // Hide the page.
    view.rerender(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={false}
      />,
    );
    expect(list).toHaveBeenCalledTimes(1);

    // Re-activate: cached rows stay visible synchronously, no loading text, silent refresh starts.
    view.rerender(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    expect(screen.getByText("缓存分享.mp4")).toBeVisible();
    expect(screen.queryByText("正在读取分享…")).not.toBeInTheDocument();
    expect(list).toHaveBeenCalledTimes(2);

    await act(async () => {
      secondRefresh.resolve({
        items: [makeShare("s-1", "缓存分享.mp4")],
        counts: { all: 1, active: 1, expired: 0 },
        nextCursor: null,
      });
    });
  });

  it("reconciles page 1 in place (removes revoked, adds new) and keeps later loaded pages", async () => {
    const list = vi
      .fn()
      // Initial page 1
      .mockResolvedValueOnce({
        items: [makeShare("s-1", "保留分享.mp4"), makeShare("s-2", "被撤销分享.mp4")],
        counts: { all: 3, active: 3, expired: 0 },
        nextCursor: "cursor-2",
      })
      // Page 2 appended
      .mockResolvedValueOnce({
        items: [makeShare("s-3", "第二页分享.mp4")],
        counts: { all: 3, active: 3, expired: 0 },
        nextCursor: null,
      })
      // Silent refresh on re-activation: s-2 gone, s-0 added, s-1 updated
      .mockResolvedValueOnce({
        items: [makeShare("s-0", "新增分享.mp4"), makeShare("s-1", "保留分享-已更新.mp4")],
        counts: { all: 3, active: 3, expired: 0 },
        nextCursor: "cursor-2",
      });

    const port = sharePort({ list });
    const view = render(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    expect(await screen.findByText("被撤销分享.mp4")).toBeVisible();
    screen.getByRole("button", { name: "加载更多分享" }).click();
    expect(await screen.findByText("第二页分享.mp4")).toBeVisible();

    view.rerender(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={false}
      />,
    );
    view.rerender(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText("新增分享.mp4")).toBeVisible();
      expect(screen.getByText("保留分享-已更新.mp4")).toBeVisible();
      expect(screen.queryByText("被撤销分享.mp4")).not.toBeInTheDocument();
      expect(screen.getByText("第二页分享.mp4")).toBeVisible();
    });
  });

  it("keeps cached rows and shows no error when silent refresh fails", async () => {
    const list = vi
      .fn()
      .mockResolvedValueOnce({
        items: [makeShare("s-1", "保留的分享.mp4")],
        counts: { all: 1, active: 1, expired: 0 },
        nextCursor: null,
      })
      .mockRejectedValueOnce({ code: "network_failed", messageKey: "errors.network_failed", retry: "manual" });

    const port = sharePort({ list });
    const view = render(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    expect(await screen.findByText("保留的分享.mp4")).toBeVisible();

    view.rerender(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={false}
      />,
    );
    view.rerender(
      <SharesPage
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    await waitFor(() => {
      expect(list).toHaveBeenCalledTimes(2);
    });
    // STU-B04: a failed silent revalidation keeps the rows and is silent.
    expect(screen.queryByRole("button", { name: "重试" })).not.toBeInTheDocument();
    expect(screen.getByText("保留的分享.mp4")).toBeVisible();
    expect(screen.queryByText("暂无分享")).not.toBeInTheDocument();
  });

  it("remounts empty on session change", async () => {
    const nextSessionPending = deferred<SharePage>();
    const list = vi
      .fn()
      .mockResolvedValueOnce({
        items: [makeShare("s-1", "旧会话分享.mp4")],
        counts: { all: 1, active: 1, expired: 0 },
        nextCursor: null,
      })
      .mockReturnValueOnce(nextSessionPending.promise);

    const port = sharePort({ list });
    const view = render(
      <SharesPage
        key="sess-1"
        sessionId="sess-1"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    expect(await screen.findByText("旧会话分享.mp4")).toBeVisible();

    view.rerender(
      <SharesPage
        key="sess-2"
        sessionId="sess-2"
        port={port}
        contentRevision={0}
        onSessionChanged={vi.fn()}
        active={true}
      />,
    );

    expect(screen.queryByText("旧会话分享.mp4")).not.toBeInTheDocument();
    // The words come with the spinner, after the 150 ms delay of LoadingState (UI-46).
    expect(await screen.findByText("正在读取分享…")).toBeVisible();
  });
});
