import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LoginPage } from "../../src/features/login";
import type { SessionPort, SessionStartCallbacks } from "../../src/features/login";
import { useLoginMotion } from "../../src/features/login/motion/useLoginMotion";
import { initialLoginState } from "../../src/features/login/state/reducer";
import type { LoginState } from "../../src/features/login/state/types";

let calls: Array<{ element: Element; frames: Keyframe[]; animation: Animation }>;
let callbacks: SessionStartCallbacks;
const port: SessionPort = {
  startLogin: async (_method, cb) => { callbacks = cb; return { attemptId: "a" }; },
  submitLoginCode: async () => {}, cancelLogin: async () => {}, logout: async () => {},
};

beforeEach(() => {
  calls = [];
  vi.stubGlobal("matchMedia", undefined);
  Element.prototype.animate = vi.fn(function (this: Element, frames: Keyframe[] | PropertyIndexedKeyframes) {
    const animation = { playState: "running", pending: false, finished: new Promise(() => {}), cancel: vi.fn(), commitStyles: vi.fn() } as unknown as Animation;
    calls.push({ element: this, frames: frames as Keyframe[], animation });
    return animation;
  });
});
afterEach(() => { vi.restoreAllMocks(); document.documentElement.removeAttribute("data-reduced-motion"); });

function mount(onAuthenticated = vi.fn()) { return render(<LoginPage sessionPort={port} onAuthenticated={onAuthenticated} />); }
function contentCalls() { return calls.filter(call => call.element.classList.contains("mp-login-content")); }

it("M-13a entrance runs once per mount and not on subpage switch", () => {
  mount();
  fireEvent.click(screen.getByRole("button", { name: "手机" }));
  expect(calls.filter(call => call.element.classList.contains("mp-login-card") && String(call.frames[0]?.transform).includes("translateY"))).toHaveLength(1);
});

it("M-13b forward and back use opposite directions", () => {
  mount();
  fireEvent.click(screen.getByRole("button", { name: "手机" }));
  expect(contentCalls()[0]!.frames[0]!.transform).toBe("translateX(16px)");
  (contentCalls()[0]!.animation as unknown as { playState: string }).playState = "finished";
  fireEvent.click(screen.getByRole("button", { name: "返回" }));
  expect(contentCalls()[1]!.frames[0]!.transform).toBe("translateX(-16px)");
});

it("M-13b rapid switches resume from current value", () => {
  mount();
  fireEvent.click(screen.getByRole("button", { name: "手机" }));
  const first = contentCalls()[0]!.animation;
  fireEvent.click(screen.getByRole("button", { name: "返回" }));
  expect(first.commitStyles).toHaveBeenCalled();
  expect(contentCalls()[1]!.frames).toHaveLength(1);
});

it("M-13b focus moves to subpage title and back to entry button", () => {
  mount();
  fireEvent.click(screen.getByRole("button", { name: "手机" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveFocus();
  fireEvent.click(screen.getByRole("button", { name: "返回" }));
  expect(screen.getByRole("button", { name: "手机" })).toHaveFocus();
});

it("M-13b non-click page change animates height from previous height", () => {
  let height = 456;
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(() => ({ height } as DOMRect));
  function Harness({ state }: { state: LoginState }) {
    const motion = useLoginMotion(state);
    return <main ref={motion.cardRef} className="mp-login-card"><div ref={motion.contentRef} className="mp-login-content"><h1>{state.page}</h1></div></main>;
  }
  const view = render(<Harness state={{ ...initialLoginState, page: "phone" }} />);
  height = 320;
  view.rerender(<Harness state={{ ...initialLoginState, page: "main" }} />);
  const animation = calls.find(call => call.frames[0]?.height !== undefined);
  expect(animation?.frames).toEqual([{ height: "456px" }, { height: "320px" }]);
  expect(contentCalls().at(-1)?.frames[0]?.transform).toBe("translateX(-16px)");
});

it("M-13b no card DOM is cloned", () => {
  const clone = vi.spyOn(Node.prototype, "cloneNode");
  const view = mount();
  fireEvent.click(screen.getByRole("button", { name: "手机" }));
  expect(clone).not.toHaveBeenCalled();
  expect(view.container.querySelectorAll(".mp-login-content")).toHaveLength(1);
  expect(view.container.querySelector(".mp-login-content-exit")).toBeNull();
});

it("M-13 reduced motion uses opacity only", () => {
  document.documentElement.dataset.reducedMotion = "true";
  mount();
  fireEvent.click(screen.getByRole("button", { name: "手机" }));
  expect(calls.flatMap(call => call.frames).every(frame => frame.transform === undefined)).toBe(true);
});

it("M-13d password AuthDenied triggers one shake", async () => {
  mount();
  fireEvent.click(screen.getByRole("button", { name: "邮箱" }));
  fireEvent.change(screen.getByLabelText("邮箱"), { target: { value: "a@example.com" } });
  fireEvent.change(screen.getByLabelText("密码"), { target: { value: "secret" } });
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "登录" })); });
  await act(async () => callbacks.onResult({ ok: false, attemptId: "a", error: { code: "auth_denied", messageKey: "auth.rejected", retry: "manual" } }));
  const shakes = calls.filter(call => call.frames.length === 6 && call.frames.every(frame => String(frame.transform).startsWith("translateX")));
  expect(shakes).toHaveLength(1);
  expect(shakes[0]!.frames.map(frame => frame.transform)).toEqual([
    "translateX(0px)", "translateX(-6px)", "translateX(6px)", "translateX(-4px)", "translateX(4px)", "translateX(0px)",
  ]);
});

it("M-13e authenticated exit does not delay onAuthenticated", async () => {
  const onAuthenticated = vi.fn(); mount(onAuthenticated);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "使用 Google 登录" })); });
  await act(async () => callbacks.onResult({ ok: true, attemptId: "a", session: { sessionId: "s", accountLabel: "test" } }));
  expect(onAuthenticated).toHaveBeenCalledOnce();
});

it("M-13b logout replays the login entrance", async () => {
  const entranceCalls = () =>
    calls.filter(
      call =>
        call.element.classList.contains("mp-login-card") &&
        String(call.frames[0]?.transform).includes("translateY"),
    );
  const onAuthenticated = vi.fn();
  const view = render(<LoginPage sessionPort={port} onAuthenticated={onAuthenticated} />);
  expect(entranceCalls()).toHaveLength(1);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "使用 Google 登录" })); });
  await act(async () => callbacks.onResult({ ok: true, attemptId: "a", session: { sessionId: "s", accountLabel: "test" } }));
  // R14a: while authenticated, nothing retriggers the entrance.
  expect(entranceCalls()).toHaveLength(1);

  view.rerender(
    <LoginPage sessionPort={port} signedOutReason="explicit_logout" onAuthenticated={onAuthenticated} />,
  );
  // R14a: the authenticated -> signed_out transition replays the M-13 entrance spring.
  expect(entranceCalls()).toHaveLength(2);
  expect(entranceCalls()[1]!.frames).toEqual([
    { opacity: 0, transform: "translateY(12px) scale(.98)" },
    { opacity: 1, transform: "translateY(0) scale(1)" },
  ]);
  // The authenticated-phase exit fade is cancelled so it cannot suppress the replay.
  const exit = calls.find(
    call => call.element.classList.contains("mp-login-card") && call.frames[0]?.transform === "scale(1)",
  );
  expect(exit).toBeDefined();
  expect(exit!.animation.cancel).toHaveBeenCalled();
});

it("M-13a qr loading reserves the qr box and hidden hints", async () => {
  const view = mount();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "扫码" })); });
  const box = view.container.querySelector(".mp-login-qr-box");
  expect(box).not.toBeNull();
  expect(box).toHaveClass("mp-login-qr-box--loading");
  expect(box).toHaveTextContent("正在生成二维码");
  expect(view.container.querySelectorAll(".mp-login-qr-svg")).toHaveLength(0);
  const reserved = Array.from(view.container.querySelectorAll(".mp-login-qr-reserved"));
  expect(reserved).toHaveLength(3);
  expect(reserved.map(node => node.textContent)).toEqual([
    "等待手机确认",
    "打开 PikPak 手机 App，扫一扫登录",
    "扫码并在手机上确认后，将自动返回本应用完成登录。",
  ]);
  expect(view.container.querySelector(".mp-login-status-box")).toBeNull();
});
