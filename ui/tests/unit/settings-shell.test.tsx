import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SettingsModal, useSettings, type PreferenceKey, type SettingsPort, type SettingsSnapshot } from "../../src/features/settings";
import { zhCN } from "../../src/locales/zh-CN";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port, sessionId = "s1", open = true, onClose = () => {} }: {
  port: SettingsPort;
  sessionId?: string;
  open?: boolean;
  onClose?: () => void;
}) {
  const settings = useSettings({ port, sessionId, open });
  return open ? <SettingsModal open port={port} settings={settings} onClose={onClose} /> : null;
}

describe("Settings shell", () => {
  it("hides 播放 and hides 代理 when testProxy capability is absent", async () => {
    const base = createSyntheticSettingsPort("default");
    const portWithoutProxy: SettingsPort = {
      get: base.get,
      update: base.update,
    };
    render(<Harness port={portWithoutProxy} />);
    await waitFor(() => expect(screen.getByRole("button", { name: "基本" })).toBeInTheDocument());
    expect(screen.queryByRole("button", { name: "播放" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "代理" })).not.toBeInTheDocument();
  });

  it("M7B-U-01: loads once on mount, does not poll on failure, retries on user click, and refreshes once on reopen", async () => {
    const base = createSyntheticSettingsPort("default");
    let shouldFail = true;
    const getSpy = vi.fn<SettingsPort["get"]>(async (input) => {
      if (shouldFail) throw new Error("storage_failed");
      return base.get(input);
    });
    const failPort: SettingsPort = { get: getSpy, update: base.update };

    render(<Harness port={failPort} open={true} />);
    expect(await screen.findByText("无法加载设置，请稍后重试。")).toBeInTheDocument();
    await act(async () => {
      await new Promise((r) => setTimeout(r, 30));
    });
    expect(getSpy).toHaveBeenCalledTimes(1);

    shouldFail = false;
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await screen.findByRole("switch", { name: "开机自动启动" });
    expect(getSpy).toHaveBeenCalledTimes(2);

    const okSpy = vi.fn<SettingsPort["get"]>((input) => base.get(input));
    const okPort: SettingsPort = { get: okSpy, update: base.update };
    const { rerender } = render(<Harness port={okPort} open={true} />);
    await screen.findByRole("switch", { name: "开机自动启动" });
    expect(okSpy).toHaveBeenCalledTimes(1);

    rerender(<Harness port={okPort} open={false} />);
    rerender(<Harness port={okPort} open={true} />);
    await waitFor(() => expect(okSpy).toHaveBeenCalledTimes(2));
  });

  it("M7B-U-07: maps all recovered preference keys to localized titles", async () => {
    const allKeys = Object.keys(zhCN.settings.keyTitles) as PreferenceKey[];
    const base = createSyntheticSettingsPort("default");
    const port: SettingsPort = {
      ...base,
      async get(input) {
        const snap = await base.get(input);
        return { ...snap, recoveredKeys: allKeys };
      },
    };
    render(<Harness port={port} />);
    const notice = await screen.findByText(/部分设置读取异常，已恢复默认值/);
    for (const key of allKeys) {
      expect(notice.textContent).not.toContain(key);
      expect(notice.textContent).toContain(zhCN.settings.keyTitles[key]);
    }
  });

  it("M7B-U-05: resets cacheClearing and updateChecking on session change", async () => {
    const base = createSyntheticSettingsPort("default");
    let resolveCache!: (v: { cleared: boolean; cacheBytes: number }) => void;
    let resolveUpdate!: (v: { status: "up_to_date"; currentVersion: string }) => void;
    const port: SettingsPort = {
      ...base,
      clearCache: () => new Promise((r) => { resolveCache = r; }),
      checkUpdate: () => new Promise((r) => { resolveUpdate = r; }),
    };

    function HookHarness({ sessionId }: { sessionId: string }) {
      const s = useSettings({ port, sessionId, open: true });
      return (
        <div>
          <span data-testid="clearing">{String(s.cacheClearing)}</span>
          <span data-testid="checking">{String(s.updateChecking)}</span>
          <button type="button" onClick={() => void s.clearCache()}>clear</button>
          <button type="button" onClick={() => void s.checkUpdate()}>check</button>
        </div>
      );
    }

    const { rerender } = render(<HookHarness sessionId="s1" />);
    await waitFor(() => expect(screen.getByTestId("clearing")).toHaveTextContent("false"));
    fireEvent.click(screen.getByText("clear"));
    fireEvent.click(screen.getByText("check"));
    expect(screen.getByTestId("clearing")).toHaveTextContent("true");
    expect(screen.getByTestId("checking")).toHaveTextContent("true");

    rerender(<HookHarness sessionId="s2" />);
    expect(screen.getByTestId("clearing")).toHaveTextContent("false");
    expect(screen.getByTestId("checking")).toHaveTextContent("false");
    resolveCache({ cleared: true, cacheBytes: 0 });
    resolveUpdate({ status: "up_to_date", currentVersion: "0.7.0" });
  });

  it("discards stale session load results when sessionId changes", async () => {
    let resolveFirst!: (val: SettingsSnapshot) => void;
    const base = createSyntheticSettingsPort("default");
    const port: SettingsPort = {
      get: vi.fn<SettingsPort["get"]>(({ expectedSessionId }) => {
        if (expectedSessionId === "s1") {
          return new Promise<SettingsSnapshot>((resolve) => { resolveFirst = resolve; });
        }
        return base.get({ expectedSessionId });
      }),
      update: base.update,
    };

    const { rerender } = render(<Harness port={port} sessionId="s1" />);
    rerender(<Harness port={port} sessionId="s2" />);
    await waitFor(() => expect(screen.getByRole("switch", { name: "开机自动启动" })).toBeInTheDocument());

    const staleSnap = await base.get({ expectedSessionId: "s1" });
    staleSnap.summary.values["desktop.launch_at_login"] = true;
    resolveFirst(staleSnap);

    await waitFor(() =>
      expect(screen.getByRole("switch", { name: "开机自动启动" })).toHaveAttribute("aria-checked", "false"),
    );
  });

  it("M7B-U-15: reload() does not overwrite keys that are currently being saved", async () => {
    const base = createSyntheticSettingsPort("default");
    let resolveUpdate!: (v: Awaited<ReturnType<SettingsPort["update"]>>) => void;
    const port: SettingsPort = {
      ...base,
      update: () => new Promise((r) => { resolveUpdate = r; }),
    };

    function HookHarness() {
      const s = useSettings({ port, sessionId: "s1", open: true });
      return (
        <div>
          <span data-testid="val">{String(s.values?.["desktop.launch_at_login"])}</span>
          <button type="button" onClick={() => void s.updatePreference("desktop.launch_at_login", true)}>save</button>
          <button type="button" onClick={() => void s.reload()}>reload</button>
        </div>
      );
    }

    render(<HookHarness />);
    await waitFor(() => expect(screen.getByTestId("val")).toHaveTextContent("false"));

    fireEvent.click(screen.getByText("save"));
    expect(screen.getByTestId("val")).toHaveTextContent("true");

    await act(async () => {
      fireEvent.click(screen.getByText("reload"));
    });
    expect(screen.getByTestId("val")).toHaveTextContent("true");

    await act(async () => {
      resolveUpdate({ status: "applied", value: { kind: "bool", value: true } });
    });
    expect(screen.getByTestId("val")).toHaveTextContent("true");
  });

  it("renders a loading skeleton while pending and animates content on load-ready and category switch", async () => {
    const base = createSyntheticSettingsPort("default");
    let resolveGet!: (v: SettingsSnapshot) => void;
    const port: SettingsPort = {
      ...base,
      get: () => new Promise((r) => { resolveGet = r; }),
    };

    const animateSpy = vi.fn(
      (_keyframes: Keyframe[] | PropertyIndexedKeyframes | null, _options?: number | KeyframeAnimationOptions) => ({
        cancel: vi.fn(),
        commitStyles: vi.fn(),
        onfinish: null,
        oncancel: null,
      }),
    );
    const prevAnimate = HTMLElement.prototype.animate;
    Object.defineProperty(HTMLElement.prototype, "animate", {
      configurable: true,
      writable: true,
      value: animateSpy,
    });

    try {
      render(<Harness port={port} open={true} />);
      const status = await screen.findByRole("status");
      expect(status).toHaveTextContent(zhCN.settings.loading);
      expect(status.querySelectorAll(".mp-settings-skeleton-row")).toHaveLength(4);

      animateSpy.mockClear();
      const snap = await base.get({ expectedSessionId: "s1" });
      await act(async () => {
        resolveGet(snap);
      });
      await screen.findByRole("switch", { name: "开机自动启动" });

      const scrollEl = document.querySelector<HTMLElement>(".mp-settings-scroll");
      expect(scrollEl).not.toBeNull();
      expect(animateSpy).toHaveBeenCalled();
      const readyCall = animateSpy.mock.calls.find(
        ([keyframes]) => Array.isArray(keyframes) && (keyframes[0] as Keyframe)?.transform === "translateY(6px)",
      );
      expect(readyCall).toBeDefined();

      animateSpy.mockClear();
      scrollEl!.scrollTop = 120;
      fireEvent.click(screen.getByRole("button", { name: "外观" }));
      expect(scrollEl!.scrollTop).toBe(0);
      const switchCall = animateSpy.mock.calls.find(
        ([keyframes]) => Array.isArray(keyframes) && (keyframes[0] as Keyframe)?.transform === "translateY(6px)",
      );
      expect(switchCall).toBeDefined();
    } finally {
      Object.defineProperty(HTMLElement.prototype, "animate", {
        configurable: true,
        writable: true,
        value: prevAnimate,
      });
    }
  });
});
