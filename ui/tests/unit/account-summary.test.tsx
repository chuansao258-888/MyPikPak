import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { describe, expect, it, vi } from "vitest";
import { useAccountSummary, type AccountPort, type AccountSecuritySummary, type AccountSummaryState } from "../../src/features/account";
import { AccountPanelHost } from "./account-summary-helpers";

const GIB = 1024 ** 3;
const TRANSFER = { usedBytes: 42 * GIB, totalBytes: 500 * GIB };

function summaryWithStorage(usedBytes: number): AccountSecuritySummary {
  return {
    accountLabel: "测试账号",
    tierLabel: "高级会员",
    passwordSet: true,
    phoneMasked: "138****8888",
    emailMasked: "te***@example.com",
    facebookLabel: "已绑定",
    integrations: { mcp: "已启用", thirdParty: "1 个已授权", accessTokens: "2 个有效令牌" },
    quota: { storage: { usedBytes, totalBytes: 1024 * GIB }, transfer: TRANSFER },
    summaryAvailable: true,
  };
}

/** A refresh where only the storage sub-request failed: the rest of the summary is fresh. */
function summaryWithoutStorage(): AccountSecuritySummary {
  return { ...summaryWithStorage(0), quota: { storage: null, transfer: TRANSFER } };
}

async function flushMicrotasks(times = 12) {
  for (let i = 0; i < times; i += 1) await Promise.resolve();
}

const shownStorage = (state: { summary: AccountSecuritySummary | null }) =>
  state.summary?.quota?.storage?.usedBytes ?? null;

describe("ACC-Q02 one account summary per session", () => {
  it("ACC-Q02 summary read once per session across dialog open/close", async () => {
    const getSecuritySummary = vi.fn(async () => summaryWithStorage(128 * GIB));
    const port: AccountPort = { getSecuritySummary };
    const { rerender } = render(<AccountPanelHost port={port} open={false} />);
    await waitFor(() => expect(getSecuritySummary).toHaveBeenCalledTimes(1));

    // Open -> close -> reopen: the mounted dialog reads the app state, never the port.
    rerender(<AccountPanelHost port={port} open />);
    expect(await screen.findByText("已启用")).toBeInTheDocument();
    expect(getSecuritySummary).toHaveBeenCalledTimes(1);

    rerender(<AccountPanelHost port={port} open={false} />);
    rerender(<AccountPanelHost port={port} open />);
    expect(await screen.findByText("已启用")).toBeInTheDocument();
    expect(getSecuritySummary).toHaveBeenCalledTimes(1);
  });

  it("ACC-Q02 StrictMode open/close adds no extra read", async () => {
    const getSecuritySummary = vi.fn(async () => summaryWithStorage(128 * GIB));
    const port: AccountPort = { getSecuritySummary };
    const tree = (open: boolean) => (
      <StrictMode>
        <AccountPanelHost port={port} open={open} />
      </StrictMode>
    );
    const { rerender } = render(tree(false));
    await waitFor(() => expect(getSecuritySummary).toHaveBeenCalledTimes(1));

    rerender(tree(true));
    expect(await screen.findByText("已启用")).toBeInTheDocument();
    rerender(tree(false));
    rerender(tree(true));
    expect(await screen.findByText("已启用")).toBeInTheDocument();
    expect(getSecuritySummary).toHaveBeenCalledTimes(1);
  });

  it("ACC-Q02 dialog open during in-flight sidebar load shares the request", async () => {
    let release: (value: AccountSecuritySummary) => void = () => {};
    const getSecuritySummary = vi.fn(
      () => new Promise<AccountSecuritySummary>((resolve) => { release = resolve; }),
    );
    const port: AccountPort = { getSecuritySummary };
    const { rerender } = render(<AccountPanelHost port={port} open={false} />);
    await waitFor(() => expect(getSecuritySummary).toHaveBeenCalledTimes(1));

    // The sidebar request is still in flight when the dialog opens: no second read.
    rerender(<AccountPanelHost port={port} open />);
    expect(getSecuritySummary).toHaveBeenCalledTimes(1);

    await act(async () => { release(summaryWithStorage(128 * GIB)); await flushMicrotasks(); });
    expect(await screen.findByText("已启用")).toBeInTheDocument();
    expect(getSecuritySummary).toHaveBeenCalledTimes(1);
  });

  it("ACC-Q02 dialog retry reuses app reload", async () => {
    let failing = true;
    const getSecuritySummary = vi.fn(async () => {
      if (failing) throw new Error("ipc_failed");
      return summaryWithStorage(128 * GIB);
    });
    const port: AccountPort = { getSecuritySummary };
    const appStates: AccountSummaryState[] = [];
    render(<AccountPanelHost port={port} onStateChange={(state) => { appStates.push(state); }} />);

    // The app-level failure is what the dialog shows.
    const retry = await screen.findByRole("button", { name: "重试" });
    await waitFor(() => expect(getSecuritySummary).toHaveBeenCalledTimes(1));
    expect(appStates[appStates.length - 1]?.error).toBe(true);

    failing = false;
    appStates.length = 0;
    fireEvent.click(retry);
    expect(await screen.findByText("已启用")).toBeInTheDocument();

    expect(getSecuritySummary).toHaveBeenCalledTimes(2);
    // The app-level state (the sidebar's source) recovered: the dialog has no private copy.
    const last = appStates[appStates.length - 1];
    expect(last?.error).toBe(false);
    expect(last?.summary?.quota?.storage?.usedBytes).toBe(128 * GIB);
  });

  it("ACC-Q02 open without any read yet catches up once", async () => {
    const getSecuritySummary = vi.fn(async () => summaryWithStorage(128 * GIB));
    const port: AccountPort = { getSecuritySummary };
    const { rerender } = render(<AccountPanelHost port={port} open={false} enabled={false} />);
    expect(getSecuritySummary).not.toHaveBeenCalled();

    rerender(<AccountPanelHost port={port} open enabled={false} />);
    await waitFor(() => expect(screen.getByText("已启用")).toBeInTheDocument());
    rerender(<AccountPanelHost port={port} open={false} enabled={false} />);
    rerender(<AccountPanelHost port={port} open enabled={false} />);
    expect(getSecuritySummary).toHaveBeenCalledTimes(1);
  });
});

describe("ACC-Q03 partial quota refresh keeps displayed figures", () => {
  it("ACC-Q03 storage-only failure keeps previous storage", async () => {
    let mode: "ok" | "storageFailed" = "ok";
    let freshUsedBytes = 128 * GIB;
    const getSecuritySummary = vi.fn(async () =>
      mode === "storageFailed" ? summaryWithoutStorage() : summaryWithStorage(freshUsedBytes),
    );
    const port: AccountPort = { getSecuritySummary };
    const { result } = renderHook(() => useAccountSummary(port, "s1", true));
    await act(async () => { await flushMicrotasks(); });
    expect(shownStorage(result.current)).toBe(128 * GIB);

    mode = "storageFailed";
    await act(async () => { await result.current.loadSummary(); });
    expect(shownStorage(result.current)).toBe(128 * GIB);
    expect(result.current.summary?.quota?.transfer).toEqual(TRANSFER);

    mode = "ok";
    freshUsedBytes = 126 * GIB;
    await act(async () => { await result.current.loadSummary(); });
    expect(shownStorage(result.current)).toBe(126 * GIB);
    expect(getSecuritySummary).toHaveBeenCalledTimes(3);
  });

  it("ACC-Q03 null quota keeps the previous quota parts", async () => {
    let mode: "ok" | "noQuota" = "ok";
    const getSecuritySummary = vi.fn(async () =>
      mode === "noQuota" ? { ...summaryWithStorage(128 * GIB), quota: null } : summaryWithStorage(128 * GIB),
    );
    const port: AccountPort = { getSecuritySummary };
    const { result } = renderHook(() => useAccountSummary(port, "s1", true));
    await act(async () => { await flushMicrotasks(); });
    expect(shownStorage(result.current)).toBe(128 * GIB);

    mode = "noQuota";
    await act(async () => { await result.current.loadSummary(); });
    expect(shownStorage(result.current)).toBe(128 * GIB);
    expect(result.current.summary?.quota?.transfer).toEqual(TRANSFER);
  });

  it("ACC-Q03 new session does not inherit quota", async () => {
    const getSecuritySummary = vi.fn(async ({ expectedSessionId }: { expectedSessionId: string }) =>
      expectedSessionId === "s1"
        ? summaryWithStorage(128 * GIB)
        : { ...summaryWithStorage(0), quota: { storage: null, transfer: null } },
    );
    const port: AccountPort = { getSecuritySummary };
    const { result, rerender } = renderHook(
      ({ sessionId }: { sessionId: string }) => useAccountSummary(port, sessionId, true),
      { initialProps: { sessionId: "s1" } },
    );
    await act(async () => { await flushMicrotasks(); });
    expect(shownStorage(result.current)).toBe(128 * GIB);

    rerender({ sessionId: "s2" });
    await act(async () => { await flushMicrotasks(); });
    expect(shownStorage(result.current)).toBeNull();
    expect(result.current.summary?.quota?.transfer).toBeNull();
    expect(getSecuritySummary).toHaveBeenCalledTimes(2);
  });

  it("STU-B04 restores cached account summary synchronously on restart and isolates accounts", async () => {
    localStorage.clear();
    const firstPort: AccountPort = {
      getSecuritySummary: vi.fn().mockResolvedValue(summaryWithStorage(256 * GIB)),
    };
    const first = renderHook(() => useAccountSummary(firstPort, "s1", true, "acct-a"));
    await act(async () => { await flushMicrotasks(); });
    expect(shownStorage(first.result.current)).toBe(256 * GIB);
    first.unmount();

    // Restart with a pending network request: cached snapshot is available on the very first render.
    const neverResolvingPort: AccountPort = {
      getSecuritySummary: vi.fn(() => new Promise<AccountSecuritySummary>(() => undefined)),
    };
    const second = renderHook(() => useAccountSummary(neverResolvingPort, "s2", true, "acct-a"));
    expect(shownStorage(second.result.current)).toBe(256 * GIB);
    second.unmount();

    // Different account must not see acct-a's cached snapshot.
    const other = renderHook(() => useAccountSummary(neverResolvingPort, "s3", true, "acct-b"));
    expect(other.result.current.summary).toBeNull();
    other.unmount();
    localStorage.clear();
  });
});
