import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App, type AppProps } from "../../src/app";
import type { DrivePort } from "../../src/features/files";
import {
  initialLoginState,
  loginReducer,
  type AuthAttemptOutcome,
  type LoginMethod,
  type SessionPort,
  type SessionStartCallbacks,
} from "../../src/features/login";

const GOOGLE_METHOD: LoginMethod = { kind: "provider", provider: "google" };

function createControllableSessionPort() {
  let seq = 0;
  const callbacksByAttempt = new Map<string, SessionStartCallbacks>();
  const methods: LoginMethod[] = [];
  const cancelCalls: string[] = [];
  const logoutCalls: string[] = [];
  let failNextLaunch = false;

  const port: SessionPort = {
    async startLogin(method, callbacks) {
      if (failNextLaunch) {
        failNextLaunch = false;
        throw {
          code: "launch_failed",
          messageKey: "auth.launch_failed",
          retry: "manual",
        };
      }
      seq += 1;
      const attemptId = `attempt-${seq}`;
      methods.push(method);
      callbacksByAttempt.set(attemptId, callbacks);
      if (method.kind === "provider") {
        callbacks.onWaitingBrowser(attemptId);
      }
      return { attemptId };
    },
    async submitLoginCode() {},
    async cancelLogin(attemptId) {
      cancelCalls.push(attemptId);
    },
    async logout(sessionId) {
      logoutCalls.push(sessionId);
    },
  };

  return {
    port,
    methods,
    cancelCalls,
    logoutCalls,
    setFailNextLaunch(v: boolean) {
      failNextLaunch = v;
    },
    emitReturned(attemptId: string) {
      callbacksByAttempt.get(attemptId)?.onReturnedToApp(attemptId);
    },
    emitResult(outcome: AuthAttemptOutcome) {
      callbacksByAttempt.get(outcome.attemptId)?.onResult(outcome);
    },
  };
}

describe("login state and session isolation (FE-AC-02)", () => {
  it("fences cancelled attempt A after attempt B succeeds and ignores duplicate return callbacks", () => {
    let s = loginReducer(initialLoginState, { type: "START_REQUESTED", method: GOOGLE_METHOD });
    s = loginReducer(s, { type: "LAUNCH_SUCCEEDED", launchSeq: s.launchSeq, attemptId: "A" });
    expect(s.phase).toBe("waiting_browser");

    // Cancel A
    s = loginReducer(s, { type: "CANCEL_REQUESTED" });
    expect(s.phase).toBe("cancelled");
    expect(s.activeAttemptId).toBeNull();

    // Start B
    s = loginReducer(s, { type: "START_REQUESTED", method: GOOGLE_METHOD });
    s = loginReducer(s, { type: "LAUNCH_SUCCEEDED", launchSeq: s.launchSeq, attemptId: "B" });
    s = loginReducer(s, { type: "RETURNED_TO_APP", attemptId: "B" });
    expect(s.phase).toBe("verifying");

    // Duplicate return for B is a no-op
    const sameRef = loginReducer(s, { type: "RETURNED_TO_APP", attemptId: "B" });
    expect(sameRef).toBe(s);

    // Complete B
    s = loginReducer(s, {
      type: "ATTEMPT_SETTLED",
      outcome: {
        ok: true,
        attemptId: "B",
        session: { sessionId: "session-b", accountLabel: "账号 B" },
      },
    });
    expect(s.phase).toBe("authenticated");
    expect(s.session?.sessionId).toBe("session-b");

    // Late A outcome arrives after B is authenticated — must be ignored!
    const afterLateA = loginReducer(s, {
      type: "ATTEMPT_SETTLED",
      outcome: {
        ok: true,
        attemptId: "A",
        session: { sessionId: "session-a", accountLabel: "账号 A" },
      },
    });
    expect(afterLateA).toBe(s);
    expect(afterLateA.session?.sessionId).toBe("session-b");
  });

  it("distinguishes launch_failed, rejected, expired, and storage_failed without entering workspace", () => {
    for (const errCase of [
      { code: "launch_failed", messageKey: "auth.launch_failed" },
      { code: "rejected", messageKey: "auth.rejected" },
      { code: "expired", messageKey: "auth.expired" },
      { code: "storage_failed", messageKey: "auth.storage_failed" },
    ]) {
      let s = loginReducer(initialLoginState, { type: "START_REQUESTED", method: GOOGLE_METHOD });
      if (errCase.code === "launch_failed") {
        s = loginReducer(s, {
          type: "LAUNCH_FAILED",
          launchSeq: s.launchSeq,
          error: { code: "launch_failed", messageKey: "auth.launch_failed", retry: "manual" },
        });
      } else {
        s = loginReducer(s, { type: "LAUNCH_SUCCEEDED", launchSeq: s.launchSeq, attemptId: "att-1" });
        s = loginReducer(s, { type: "RETURNED_TO_APP", attemptId: "att-1" });
        s = loginReducer(s, {
          type: "ATTEMPT_SETTLED",
          outcome: {
            ok: false,
            attemptId: "att-1",
            error: { code: errCase.code, messageKey: errCase.messageKey, retry: "manual" },
          },
        });
      }
      expect(s.phase).toBe("failed");
      expect(s.session).toBeNull();
      expect(s.error?.code).toBe(errCase.code);
    }
  });

  it("keeps workspace closed before login, supports A cancel -> B succeed -> late A ignored, and clears state on logout / A->B->A", async () => {
    const user = userEvent.setup();
    const sessionCtrl = createControllableSessionPort();
    const driveListCalls: Array<{ parentId: string | null; expectedSessionId: string }> = [];

    const drivePort: DrivePort = {
      async listDirectory(input) {
        driveListCalls.push({
          parentId: input.parentId,
          expectedSessionId: input.expectedSessionId,
        });
        if (input.expectedSessionId === "session-b") {
          return {
            items: [
              {
                id: "b-folder",
                name: "B账号专属目录",
                kind: "folder",
                category: "folder",
                sizeBytes: null,
                starred: false, modifiedAt: null,
              },
            ],
            nextCursor: null,
          };
        }
        return {
          items: [
            {
              id: "a-file",
              name: "A账号文件.pdf",
              kind: "file",
              category: "doc",
              sizeBytes: 1024,
              starred: false, modifiedAt: "2026-11-22T10:00:00Z",
            },
          ],
          nextCursor: null,
        };
      },
    };

    render(<App sessionPort={sessionCtrl.port} drivePort={drivePort} />);

    // Unauthenticated: files are not visible
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();

    // Launch failure -> retry -> waiting -> cancel A
    sessionCtrl.setFailNextLaunch(true);
    await user.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    expect(await screen.findByText(/无法打开授权浏览器/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    expect(await screen.findByRole("button", { name: "取消登录" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "取消登录" }));
    expect(sessionCtrl.cancelCalls).toEqual(["attempt-1"]);
    expect(sessionCtrl.methods.map((m) => m.kind)).toEqual(["provider"]);

    // Start B and verify
    await user.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    act(() => {
      sessionCtrl.emitReturned("attempt-2");
    });
    expect(screen.getByText("正在确认登录")).toBeInTheDocument();

    act(() => {
      sessionCtrl.emitResult({
        ok: true,
        attemptId: "attempt-2",
        session: { sessionId: "session-b", accountLabel: "账号 B" },
      });
    });

    // B's files load
    expect(await screen.findByText("B账号专属目录")).toBeInTheDocument();

    // Late A arrives after B is logged in — interface stays on B!
    act(() => {
      sessionCtrl.emitResult({
        ok: true,
        attemptId: "attempt-1",
        session: { sessionId: "session-a", accountLabel: "账号 A" },
      });
    });
    expect(screen.getByText("B账号专属目录")).toBeInTheDocument();
    expect(screen.getByText(/账号 B/)).toBeInTheDocument();

    // Select item in B, then logout and log into A (B -> A cleanup check)
    await user.click(screen.getByRole("option", { name: /B账号专属目录/ }));
    expect(screen.getByLabelText("已选 1 项")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "退出登录" }));
    expect(sessionCtrl.logoutCalls).toEqual(["session-b"]);
    expect(screen.queryByText("B账号专属目录")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    act(() => {
      sessionCtrl.emitReturned("attempt-3");
      sessionCtrl.emitResult({
        ok: true,
        attemptId: "attempt-3",
        session: { sessionId: "session-a2", accountLabel: "账号 A" },
      });
    });

    expect(await screen.findByText("A账号文件.pdf")).toBeInTheDocument();
    expect(screen.queryByText("B账号专属目录")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("已选 1 项")).not.toBeInTheDocument();
    expect(driveListCalls.map((c) => c.expectedSessionId)).toEqual(["session-b", "session-a2"]);
  });

  it("triggers workspace retry when login verifies cleanly but initial root listing fails", async () => {
    const user = userEvent.setup();
    const sessionCtrl = createControllableSessionPort();
    const listMock = vi
      .fn()
      .mockRejectedValueOnce({ code: "network_failed", messageKey: "drive.load_failed", retry: "manual" })
      .mockResolvedValueOnce({
        items: [
          {
            id: "root-file-1",
            name: "恢复成功文件.mp4",
            kind: "file",
            category: "video",
            sizeBytes: 2048,
            starred: false, modifiedAt: null,
          },
        ],
        nextCursor: null,
      });

    render(<App sessionPort={sessionCtrl.port} drivePort={{ listDirectory: listMock }} />);
    await user.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    act(() => {
      sessionCtrl.emitReturned("attempt-1");
      sessionCtrl.emitResult({
        ok: true,
        attemptId: "attempt-1",
        session: { sessionId: "session-1", accountLabel: "测试用户" },
      });
    });

    expect(await screen.findByText("暂时无法读取此目录")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "重试加载" }));
    expect(await screen.findByText("恢复成功文件.mp4")).toBeInTheDocument();
    expect(listMock).toHaveBeenCalledTimes(2);
  });

  it("uses the formal mount projection and keeps failed logout retry visible on the login screen", async () => {
    const user = userEvent.setup();
    const sessionCtrl = createControllableSessionPort();
    const signedIn = { session: { sessionId: "restored", accountLabel: "已恢复账号" } };
    const signedOut = { session: null };
    const unsubscribe = vi.fn();
    type Attach = NonNullable<AppProps["sessionControl"]>["attach"];
    const projections: Parameters<Attach>[0][] = [];
    const errors: Parameters<Attach>[1][] = [];
    const attach: Attach = vi.fn((projection, error) => {
      projections.push(projection);
      errors.push(error);
      return unsubscribe;
    });
    const publish: Parameters<Attach>[0] = (projection) => {
      for (const receive of projections) receive(projection);
    };
    const retryLogout = vi.fn(async () => publish(signedOut));
    const listMock = vi.fn().mockResolvedValue({ items: [], nextCursor: null });
    const app = render(<>
      <App windowLabel="login" sessionPort={sessionCtrl.port}
        sessionControl={{ attach, retryLogout }} drivePort={{ listDirectory: listMock }} />
      <App windowLabel="workspace" sessionPort={sessionCtrl.port}
        sessionControl={{ attach, retryLogout }} drivePort={{ listDirectory: listMock }} />
    </>);

    expect(attach).toHaveBeenCalledTimes(2);
    const storageError = { code: "storage_failed", messageKey: "auth.storage_failed", retry: "manual" as const };
    act(() => errors[0]?.(storageError));
    expect(screen.getByText("无法恢复上次会话，请重新登录。")).toBeInTheDocument();
    act(() => publish(signedIn));
    expect(await screen.findByText("已恢复账号")).toBeInTheDocument();
    expect(listMock).toHaveBeenCalledWith(expect.objectContaining({ expectedSessionId: "restored" }));
    await user.click(screen.getByRole("button", { name: "退出登录" }));
    expect(sessionCtrl.logoutCalls).toEqual(["restored"]);
    expect(screen.getByText("已恢复账号")).toBeInTheDocument();

    act(() => publish(signedOut));
    expect(screen.queryByText("已恢复账号")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "使用 Google 登录" }));
    act(() => sessionCtrl.emitResult({ ok: true, attemptId: "attempt-1", session: signedIn.session }));
    expect(screen.queryByText("已恢复账号")).not.toBeInTheDocument();
    act(() => publish({ ...signedOut, logoutFailure: { revision: 7, error: storageError } }));
    expect(screen.getByText("退出未完成，请重试")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "重试退出" }));
    expect(retryLogout).toHaveBeenCalledExactlyOnceWith(7);
    expect(screen.queryByText("退出未完成，请重试")).not.toBeInTheDocument();
    app.unmount();
    expect(unsubscribe).toHaveBeenCalledTimes(2);
  });
});
