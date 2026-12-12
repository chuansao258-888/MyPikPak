// @vitest-environment jsdom
// AUD-R08: the shares prefetch is an "all"-filter read, so it must never paint under
// another filter, and a key change must drop the previous scope's rows, selection and cursors.
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import type { ShareFilter, SharePage, SharePort, ShareRecord } from "../../src/features/shares/state/types";
import { sharePort } from "./share-fixture";

afterEach(cleanup);

const record = (id: string, name: string, status: ShareRecord["status"]): ShareRecord => ({
  id, name, status, expirationDisplayLabel: status === "active" ? "永久有效" : null,
  createdAt: "2026-11-23T00:00:00Z", modifiedAt: null, sizeBytes: 1024,
  viewCount: 1, saveCount: 0, followerCount: 0, fileCount: 1, entryKind: "file",
});

const permanent = record("share-permanent", "永久分享.mp4", "active");
const expiredRecord = record("share-expired", "过期分享.zip", "expired");
const counts = { all: 2, active: 1, expired: 1 };

/** The prefetched "all" page: one permanent row, a second page behind a cursor. */
const allPage = (): SharePage => ({ items: [permanent], nextCursor: "cursor-all-2", counts });
const expiredPage = (): SharePage => ({ items: [expiredRecord], nextCursor: null, counts });

interface ListCall {
  expectedSessionId: string;
  statusFilter: ShareFilter;
  cursor: string | null;
}

function makePort(
  behaviour: (input: ListCall) => Promise<SharePage>,
  overrides: Partial<SharePort> = {},
) {
  const calls: ListCall[] = [];
  const list = vi.fn(async (input: ListCall) => {
    calls.push({ ...input });
    return behaviour(input);
  });
  return { calls, port: sharePort({ list, ...overrides }) };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => { resolve = res; });
  return { promise, resolve };
}

function renderPage(port: SharePort, prefetchedSnapshot: SharePage | null, sessionId = "sess-1") {
  return render(<SharesPage sessionId={sessionId} port={port} contentRevision={0}
    onSessionChanged={vi.fn()} active prefetchedSnapshot={prefetchedSnapshot} />);
}

const chip = (label: string) => screen.getByRole("button", { name: new RegExp(`^${label}`) });

describe("shares prefetch is filter-scoped (AUD-R08)", () => {
  it("shares_expired_never_reuses_all_snapshot", async () => {
    const { calls, port } = makePort((input) => Promise.resolve(
      input.statusFilter === "expired" ? expiredPage() : allPage(),
    ), { issueConfirmation: vi.fn().mockResolvedValue({ confirmationToken: "token-1", shareIds: [permanent.id] }), revoke: vi.fn() });
    renderPage(port, allPage());

    expect(await screen.findByText("永久分享.mp4")).toBeVisible();
    // CONS-R8 (SEL-A06): the row action verb is 取消分享.
    expect(screen.getByRole("button", { name: `取消分享 ${permanent.name}` })).toBeEnabled();
    fireEvent.click(chip("已过期"));
    // Stale rows are dropped before the filtered read lands, so the permanent share
    // can neither be seen nor actioned under 已过期.
    expect(screen.queryByText("永久分享.mp4")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: `取消分享 ${permanent.name}` })).not.toBeInTheDocument();

    expect(await screen.findByText("过期分享.zip")).toBeVisible();
    expect(calls.some((call) => call.statusFilter === "expired")).toBe(true);
    // The prefetched page-2 cursor belongs to the "all" scope.
    expect(calls.filter((call) => call.statusFilter === "expired").every((call) => call.cursor !== "cursor-all-2")).toBe(true);
  });

  it("reads the filtered local snapshot instead of the all prefetch", async () => {
    const loadSnapshot = vi.fn(async (input: { statusFilter: ShareFilter }) =>
      input.statusFilter === "expired" ? expiredPage() : allPage());
    const { calls, port } = makePort(() => Promise.reject({
      code: "network_failed", messageKey: "errors.network_failed", retry: "manual",
    }), { loadSnapshot });
    renderPage(port, allPage());
    expect(await screen.findByText("永久分享.mp4")).toBeVisible();

    fireEvent.click(chip("已过期"));
    expect(await screen.findByText("过期分享.zip")).toBeVisible();
    expect(loadSnapshot).toHaveBeenCalledWith({ expectedSessionId: "sess-1", statusFilter: "expired" });
    await waitFor(() => expect(calls.some((call) => call.statusFilter === "expired")).toBe(true));
  });

  it("shows an error when a filter change has neither a matching cache nor the network", async () => {
    const { port } = makePort((input) => Promise.reject(
      input.statusFilter === "expired"
        ? { code: "network_failed", messageKey: "errors.network_failed", retry: "manual" }
        : { code: "unexpected", messageKey: "errors.network_failed", retry: "manual" },
    ), { loadSnapshot: async (input: { statusFilter: ShareFilter }) => (input.statusFilter === "all" ? allPage() : null) });
    renderPage(port, allPage());
    expect(await screen.findByText("永久分享.mp4")).toBeVisible();

    fireEvent.click(chip("已过期"));
    // CONS-R10: first-load failure without data shows the centred failure state with 重试.
    expect(await screen.findByRole("heading", { name: "无法读取分享列表" })).toBeVisible();
    expect(screen.getByRole("button", { name: "重试" })).toBeVisible();
    expect(screen.queryByText("永久分享.mp4")).not.toBeInTheDocument();
    expect(document.querySelector(".mp-share-tail")?.getAttribute("data-pagination-status")).toBe("initial_error");
  });

  it("keeps the filtered cache silently when the refresh fails", async () => {
    const { calls, port } = makePort(() => Promise.reject({
      code: "network_failed", messageKey: "errors.network_failed", retry: "manual",
    }), { loadSnapshot: async () => expiredPage() });
    renderPage(port, allPage());
    await waitFor(() => expect(calls.length).toBeGreaterThan(0));

    fireEvent.click(chip("已过期"));
    expect(await screen.findByText("过期分享.zip")).toBeVisible();
    await waitFor(() => expect(calls.some((call) => call.statusFilter === "expired")).toBe(true));
    expect(screen.queryByText("永久分享.mp4")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "重试" })).not.toBeInTheDocument();
    expect(screen.getByText("过期分享.zip")).toBeVisible();
  });

  it("drops a stale filtered response when the filter is switched back before it lands", async () => {
    let resolveExpired!: (page: SharePage) => void;
    const expiredPending = new Promise<SharePage>((resolve) => { resolveExpired = resolve; });
    const { calls, port } = makePort((input) => input.statusFilter === "expired"
      ? expiredPending
      : Promise.resolve(allPage()));
    renderPage(port, allPage());
    expect(await screen.findByText("永久分享.mp4")).toBeVisible();

    fireEvent.click(chip("已过期"));
    expect(screen.queryByText("永久分享.mp4")).not.toBeInTheDocument();
    fireEvent.click(chip("全部"));
    expect(await screen.findByText("永久分享.mp4")).toBeVisible();

    await act(async () => {
      resolveExpired({ items: [], nextCursor: null, counts: { all: 2, active: 1, expired: 0 } });
    });
    expect(screen.getByText("永久分享.mp4")).toBeVisible();
    expect(screen.queryByText("暂无分享")).not.toBeInTheDocument();
    expect(calls.filter((call) => call.statusFilter === "all").length).toBeGreaterThan(0);
  });

  it("clears rows, selection and cursors on a session change", async () => {
    const nextSession = deferred<SharePage>();
    const { calls, port } = makePort((input) => (input.expectedSessionId === "sess-1"
      ? Promise.resolve(allPage())
      : nextSession.promise));
    const view = renderPage(port, allPage(), "sess-1");
    const checkbox = await screen.findByRole("checkbox", { name: /永久分享/ });
    fireEvent.click(checkbox);
    expect(screen.getByLabelText("已选 1 项")).toBeVisible();

    view.rerender(<SharesPage sessionId="sess-2" port={port} contentRevision={0}
      onSessionChanged={vi.fn()} active prefetchedSnapshot={null} />);

    expect(screen.queryByText("永久分享.mp4")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("已选 1 项")).not.toBeInTheDocument();
    const forNextSession = calls.filter((call) => call.expectedSessionId === "sess-2");
    expect(forNextSession.length).toBeGreaterThan(0);
    expect(forNextSession.every((call) => call.cursor === null)).toBe(true);

    await act(async () => { nextSession.resolve({ items: [], nextCursor: null, counts }); });
  });
});
