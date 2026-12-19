import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LoginPage } from "../../src/features/login";
import type { LoginMethod, SessionPort, SessionStartCallbacks } from "../../src/features/login";

const QR_SVG = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 21 21\"><rect width=\"21\" height=\"21\"/></svg>";

function createHarness() {
  let seq = 0;
  const byAttempt = new Map<string, SessionStartCallbacks>();
  const started: LoginMethod[] = [];
  const cancels: string[] = [];
  const codeSubmits: Array<{ attemptId: string; code: string }> = [];
  let submitMode: "ok" | "reject" | "pending" = "ok";
  let releaseSubmit: (() => void) | undefined;

  const port: SessionPort = {
    async startLogin(method, callbacks) {
      started.push(method);
      seq += 1;
      const attemptId = `att-${seq}`;
      byAttempt.set(attemptId, callbacks);
      if (method.kind === "phoneCode") callbacks.onCodeSent(attemptId);
      if (method.kind === "qrCode") callbacks.onQrReady(attemptId, QR_SVG, 120);
      return { attemptId };
    },
    async submitLoginCode(attemptId, code) {
      codeSubmits.push({ attemptId, code });
      if (submitMode === "reject") {
        throw { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" };
      }
      if (submitMode === "pending") {
        return new Promise<void>((resolve) => {
          releaseSubmit = resolve;
        });
      }
    },
    async cancelLogin(attemptId) {
      cancels.push(attemptId);
    },
    async logout() {},
  };

  return {
    port,
    started,
    cancels,
    codeSubmits,
    setSubmitMode(mode: "ok" | "reject" | "pending") {
      submitMode = mode;
    },
    releasePendingSubmit() {
      releaseSubmit?.();
    },
    emit(attemptId: string, send: (callbacks: SessionStartCallbacks) => void) {
      const callbacks = byAttempt.get(attemptId);
      if (callbacks) send(callbacks);
    },
  };
}

async function openPhoneCodeStage() {
  fireEvent.click(screen.getByRole("button", { name: "手机" }));
  fireEvent.change(screen.getByLabelText("手机号", { selector: "input" }), { target: { value: "+005550102030" } });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "获取验证码" }));
  });
}

afterEach(() => {
  vi.useRealTimers();
});

describe("AUTH-2B login pages (UI-L1, UI-L2)", () => {
  it("UI-L1 qr scanned shows confirm-on-phone overlay", async () => {
    const h = createHarness();
    render(<LoginPage sessionPort={h.port} onAuthenticated={vi.fn()} />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "扫码" })));
    act(() => h.emit("att-1", c => c.onQrScanned("att-1")));
    expect(screen.getByText("扫描成功")).toBeInTheDocument();
    expect(screen.getByText("扫描成功").closest('[role="alert"]')?.querySelectorAll("svg")).toHaveLength(1);
    expect(screen.getByText("请在手机端确认登录")).toBeInTheDocument();
    const qr = screen.getByRole("img", { name: "扫码登录" });
    expect(qr.querySelector(".mp-login-qr-svg svg")).toBeInTheDocument();
    expect(qr.querySelector(".mp-login-qr-scanned-icon circle")).toBeInTheDocument();
    expect(qr.querySelector(".mp-login-qr-scanned-icon path")).toBeInTheDocument();
    expect(qr).toHaveClass("mp-login-qr-box--scanned");
    expect(qr).not.toHaveClass("mp-login-qr-box--dim");
    expect(screen.getByText("打开 PikPak 手机 App，扫一扫登录")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "刷新二维码" })).not.toBeInTheDocument();
  });

  it("UI-L1 qr scanned is ignored for a stale attempt", async () => {
    const h = createHarness();
    render(<LoginPage sessionPort={h.port} onAuthenticated={vi.fn()} />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "扫码" })));
    act(() => h.emit("att-1", c => c.onQrScanned("stale")));
    expect(screen.queryByText("扫描成功")).not.toBeInTheDocument();
  });

  it("UI-L1 qr launch failure shows load-failed notice not denial", async () => {
    const h = createHarness();
    h.port.startLogin = async () => { throw { code: "launch_failed", messageKey: "auth.launch_failed", retry: "manual" }; };
    render(<LoginPage sessionPort={h.port} onAuthenticated={vi.fn()} />);
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "扫码" })));
    expect(screen.getByText("二维码获取失败，请刷新重试。")).toBeInTheDocument();
    expect(screen.queryByText("授权未获得批准，请重新发起授权。")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "刷新二维码" })).toBeInTheDocument();
  });
  it("UI-L1 main page shows providers and quick operations", () => {
    const harness = createHarness();
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "使用 Facebook 登录" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "使用 Apple 登录" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "手机" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "邮箱" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "扫码" })).toBeInTheDocument();
    expect(harness.started).toEqual([]);
  });

  it("UI-L1 back cancels active attempt", async () => {
    const harness = createHarness();
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "扫码" }));
    });
    expect(harness.started).toEqual([{ kind: "qrCode" }]);
    expect(await screen.findByText("等待手机确认")).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "返回" }));
    });
    expect(harness.cancels).toEqual(["att-1"]);
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
  });

  it("UI-L1 qr denied keeps qr and back returns to main", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-01T10:00:00Z"));
    const harness = createHarness();
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "扫码" }));
    });
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();

    // R12: access_denied while the ticket is still valid — the QR stays rendered
    // dimmed under an overlay that says denied, refresh and back both work.
    act(() => {
      harness.emit("att-1", (callbacks) =>
        callbacks.onResult({
          ok: false,
          attemptId: "att-1",
          error: { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" },
        }),
      );
    });
    expect(screen.getByText("授权未获得批准，请重新发起授权。")).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "扫码登录" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "刷新二维码" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "返回" }));
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
  });

  it("UI-L1 qr expired keeps qr with refresh", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-01T10:00:00Z"));
    const harness = createHarness();
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "扫码" }));
    });
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();

    // R12: the ticket-deadline failure (expired_token) keeps the QR rendered
    // with the expiry overlay and a working refresh.
    act(() => {
      vi.advanceTimersByTime(121_000);
    });
    act(() => {
      harness.emit("att-1", (callbacks) =>
        callbacks.onResult({
          ok: false,
          attemptId: "att-1",
          error: { code: "auth_expired", messageKey: "auth.expired", retry: "manual" },
        }),
      );
    });
    expect(screen.getByText("二维码已过期，请刷新后重新扫码。")).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "扫码登录" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "刷新二维码" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "返回" })).toBeInTheDocument();
  });

  it("UI-L1 QR refresh in the expired window replaces the dead attempt", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-01T10:00:00Z"));
    const harness = createHarness();
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "扫码" }));
    });
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();

    // R12: ticket deadline passes while the UI still tracks the dead attempt —
    // refresh must cancel, restart and adopt the new attempt's QR.
    act(() => {
      vi.advanceTimersByTime(121_000);
    });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "刷新二维码" }));
    });
    expect(harness.cancels).toEqual(["att-1"]);
    expect(harness.started).toEqual([{ kind: "qrCode" }, { kind: "qrCode" }]);
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();

    // The old attempt's late expiry result is fenced: the live QR page stays scan-ready.
    act(() => {
      harness.emit("att-1", (callbacks) =>
        callbacks.onResult({
          ok: false,
          attemptId: "att-1",
          error: { code: "auth_expired", messageKey: "auth.expired", retry: "manual" },
        }),
      );
    });
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("UI-L2 signed-out reason never resets an in-flight QR attempt", async () => {
    const harness = createHarness();
    const { rerender } = render(
      <LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />,
    );
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "扫码" }));
    });
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();

    // R12: the live shell re-publishes explicit_logout on every projection while
    // a QR attempt is in flight; the R10 reset must not kick the user off the page.
    rerender(
      <LoginPage
        sessionPort={harness.port}
        signedOutReason="explicit_logout"
        onAuthenticated={vi.fn()}
      />,
    );
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "扫码登录" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "使用 Google 登录" })).not.toBeInTheDocument();
  });

  it("UI-L1 qr settle during verifying keeps the qr for the overlay", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-01T10:00:00Z"));
    const harness = createHarness();
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "扫码" }));
    });
    expect(screen.getByText("等待手机确认")).toBeInTheDocument();
    // R12a: live timing can settle while the phase already left waiting_scan;
    // the QR page must still keep its QR for the denied overlay.
    act(() => {
      harness.emit("att-1", (callbacks) => callbacks.onReturnedToApp("att-1"));
    });
    act(() => {
      harness.emit("att-1", (callbacks) =>
        callbacks.onResult({
          ok: false,
          attemptId: "att-1",
          error: { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" },
        }),
      );
    });
    expect(screen.getByRole("img", { name: "扫码登录" })).toBeInTheDocument();
    expect(screen.getByText("授权未获得批准，请重新发起授权。")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "刷新二维码" })).toBeInTheDocument();
  });

  it("UI-L2 code resend countdown", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-01T10:00:00Z"));
    const harness = createHarness();
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await openPhoneCodeStage();
    expect(harness.started).toEqual([{ kind: "phoneCode", phone: "+005550102030" }]);
    expect(screen.getByRole("timer")).toHaveTextContent("60 秒后可重新发送");

    act(() => {
      vi.advanceTimersByTime(59_000);
    });
    expect(screen.getByRole("timer")).toHaveTextContent("1 秒后可重新发送");
    expect(screen.queryByRole("button", { name: "重新发送验证码" })).not.toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1_000);
    });
    expect(screen.getByRole("button", { name: "重新发送验证码" })).toBeInTheDocument();
  });

  it("UI-L2 submit disabled while pending", async () => {
    const harness = createHarness();
    harness.setSubmitMode("pending");
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await openPhoneCodeStage();
    fireEvent.change(screen.getByLabelText("验证码", { selector: "input" }), { target: { value: "246810" } });

    let clickDone = false;
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "验证并登录" }));
      await Promise.resolve();
      clickDone = true;
    });
    expect(clickDone).toBe(true);
    expect(harness.codeSubmits).toEqual([{ attemptId: "att-1", code: "246810" }]);
    expect(screen.getByRole("button", { name: "验证并登录" })).toBeDisabled();

    await act(async () => {
      harness.releasePendingSubmit();
      await Promise.resolve();
    });
    expect(screen.getByRole("button", { name: "验证并登录" })).toBeEnabled();
  });

  it("UI-L2 error shown inline", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-01T10:00:00Z"));
    const harness = createHarness();
    harness.setSubmitMode("reject");
    render(<LoginPage sessionPort={harness.port} onAuthenticated={vi.fn()} />);
    await openPhoneCodeStage();
    fireEvent.change(screen.getByLabelText("验证码", { selector: "input" }), { target: { value: "000000" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "验证并登录" }));
    });

    expect(screen.getByRole("alert")).toHaveTextContent("授权未获得批准，请重新发起授权。");
    // R8: the attempt stays in waiting_code — same inputs remain, no new code was sent
    expect(screen.getByLabelText("验证码", { selector: "input" })).toBeInTheDocument();
    expect(screen.getByLabelText("手机号", { selector: "input" })).toHaveValue("+005550102030");

    act(() => {
      vi.advanceTimersByTime(5_000);
    });
    expect(screen.getByRole("timer")).toHaveTextContent("55 秒后可重新发送");

    // phone_not_registered is terminal and returns to the main page with the R2 notice
    harness.setSubmitMode("ok");
    act(() => {
      harness.emit("att-1", (callbacks) =>
        callbacks.onResult({
          ok: false,
          attemptId: "att-1",
          error: { code: "phone_not_registered", messageKey: "auth.phone_not_registered", retry: "manual" },
        }),
      );
    });
    expect(screen.getByRole("alert")).toHaveTextContent(
      "该手机号尚未注册 PikPak，请先在官方 App 注册。",
    );
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
  });

  it("UI-L2 logout reset shows the main login page", async () => {
    const harness = createHarness();
    const onAuthenticated = vi.fn();
    const { rerender } = render(
      <LoginPage sessionPort={harness.port} onAuthenticated={onAuthenticated} />,
    );
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    });
    act(() => {
      harness.emit("att-1", (callbacks) =>
        callbacks.onResult({
          ok: true,
          attemptId: "att-1",
          session: { sessionId: "s-r10-invented", accountLabel: "r10-invented-account" },
        }),
      );
    });
    expect(onAuthenticated).toHaveBeenCalledWith({
      sessionId: "s-r10-invented",
      accountLabel: "r10-invented-account",
    });
    expect(screen.queryByRole("heading", { name: "已退出 MyPikPak" })).not.toBeInTheDocument();

    rerender(
      <LoginPage
        sessionPort={harness.port}
        signedOutReason="explicit_logout"
        onAuthenticated={onAuthenticated}
      />,
    );
    // R14: SESSION_RESET puts the reducer back to signed_out on main, which renders
    // the normal login page directly (no acknowledgment card step).
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "已退出 MyPikPak" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "重新登录" })).not.toBeInTheDocument();
  });

  it("UI-L2 signed-out state never hijacks subpage navigation", () => {
    const harness = createHarness();
    render(
      <LoginPage
        sessionPort={harness.port}
        signedOutReason="explicit_logout"
        onAuthenticated={vi.fn()}
      />,
    );
    // R14: signed out on main is the login page, not an acknowledgment card.
    expect(screen.getByRole("button", { name: "使用 Google 登录" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "已退出 MyPikPak" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "手机" }));
    expect(screen.getByRole("tablist", { name: "手机登录方式" })).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "验证码" })).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "密码" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "已退出 MyPikPak" })).not.toBeInTheDocument();
  });
});
