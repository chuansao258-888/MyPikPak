import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useStorageRefresh } from "../../src/app/hooks/useStorageRefresh";
import { useAccountSummary } from "../../src/features/account";
import type { AccountPort, AccountSecuritySummary } from "../../src/features/account";

function summaryWithUsage(usedBytes: number): AccountSecuritySummary {
  return {
    accountLabel: "测试账号",
    tierLabel: null,
    passwordSet: null,
    phoneMasked: null,
    emailMasked: null,
    facebookLabel: null,
    integrations: { webdav: null, mcp: null, thirdParty: null, accessTokens: null },
    quota: { storage: { usedBytes, totalBytes: 1024 * 1024 ** 3 }, transfer: null },
    summaryAvailable: true,
  };
}

async function flushMicrotasks(times = 8) {
  for (let i = 0; i < times; i += 1) await Promise.resolve();
}

describe("useStorageRefresh (ACC-Q01)", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("ACC-Q01 debounces triggers into one request after 1.5 s", async () => {
    const load = vi.fn(async () => undefined);
    const { result } = renderHook(() => useStorageRefresh({ load, enabled: true, resetKey: "s1" }));

    act(() => { result.current(); result.current(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1400); });
    expect(load).not.toHaveBeenCalled();

    // A later trigger restarts the 1.5 s window; all triggers collapse into one request.
    act(() => { result.current(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1400); });
    expect(load).not.toHaveBeenCalled();
    await act(async () => { await vi.advanceTimersByTimeAsync(100); });
    expect(load).toHaveBeenCalledTimes(1);

    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("ACC-Q01 a trigger during a request causes exactly one follow-up", async () => {
    let release: () => void = () => undefined;
    const load = vi.fn(() => new Promise<void>((resolve) => { release = resolve; }));
    const { result } = renderHook(() => useStorageRefresh({ load, enabled: true, resetKey: "s1" }));

    act(() => { result.current(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(load).toHaveBeenCalledTimes(1);

    // Two triggers land while the first request is still in flight.
    act(() => { result.current(); result.current(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(load).toHaveBeenCalledTimes(1);

    await act(async () => { release(); await flushMicrotasks(); });
    expect(load).toHaveBeenCalledTimes(2);
    await act(async () => { await vi.advanceTimersByTimeAsync(5000); });
    expect(load).toHaveBeenCalledTimes(2);
    release();
  });

  it("ACC-Q01 failure keeps the previous quota", async () => {
    let failing = false;
    const getSecuritySummary = vi.fn(async ({ expectedSessionId }: { expectedSessionId: string }) => {
      if (expectedSessionId !== "s1") throw new Error("session_changed");
      if (failing) throw new Error("ipc_failed");
      return summaryWithUsage(128 * 1024 ** 3);
    });
    const port: AccountPort = { getSecuritySummary };
    const { result } = renderHook(() => {
      const account = useAccountSummary(port, "s1", true);
      const notify = useStorageRefresh({ load: account.loadSummary, enabled: true, resetKey: "s1" });
      return { account, notify };
    });

    await act(async () => { await flushMicrotasks(); });
    expect(result.current.account.summary?.quota?.storage?.usedBytes).toBe(128 * 1024 ** 3);
    expect(result.current.account.error).toBe(false);

    failing = true;
    act(() => { result.current.notify(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    await act(async () => { await flushMicrotasks(); });

    expect(port.getSecuritySummary).toHaveBeenCalledTimes(2);
    // Rule (4): the stale figure stays on screen, no error surfaces.
    expect(result.current.account.summary?.quota?.storage?.usedBytes).toBe(128 * 1024 ** 3);
    expect(result.current.account.loading).toBe(false);
  });
});
