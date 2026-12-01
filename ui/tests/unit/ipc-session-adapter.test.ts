import { afterEach, describe, expect, it, vi } from "vitest";
import { createSessionAdapter } from "../../src/ipc/sessionAdapter";

type TestChannel = { onmessage: (value: unknown) => void };

const ipc = vi.hoisted(() => ({
  sessionGet: vi.fn(),
  sessionStartLogin: vi.fn(),
  sessionSubmitLoginCode: vi.fn().mockResolvedValue(null),
  sessionCancelLogin: vi.fn().mockResolvedValue(null),
  sessionLogout: vi.fn().mockResolvedValue(null),
  sessionSubscribe: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    constructor(public onmessage: (value: unknown) => void) {}
  },
}));
vi.mock("../../src/ipc/generated/bindings", () => ({ commands: ipc }));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((complete) => { resolve = complete; });
  return { promise, resolve };
}

function callbacks() {
  return {
    onWaitingBrowser: vi.fn(),
    onCodeSent: vi.fn(),
    onQrReady: vi.fn(),
    onQrScanned: vi.fn(),
    onWaitingScan: vi.fn(),
    onReturnedToApp: vi.fn(),
    onResult: vi.fn(),
  };
}

function attempt(attemptId: string, seq: number, kind: string) {
  return { attemptId, seq, kind };
}

function settled(attemptId: string, seq: number) {
  return {
    ...attempt(attemptId, seq, "settled"),
    result: { ok: true, session: { sessionId: "session-1", accountLabel: "A" } },
  };
}

function session(revision: number, sessionId: string | null, kind = "delta") {
  return {
    kind, revision, sessionId,
    phase: sessionId ? "authenticated" : "signed_out",
    session: sessionId ? { sessionId, accountLabel: sessionId } : null,
  };
}

afterEach(() => {
  vi.clearAllMocks();
  vi.useRealTimers();
});

describe("formal IPC session adapter", () => {
  it("delivers buffered attempt events only after returning its ID and drops duplicate terminal events", async () => {
    vi.useFakeTimers();
    const response = deferred<{ attemptId: string }>();
    let channel!: TestChannel;
    ipc.sessionStartLogin.mockImplementation((_input, target: TestChannel) => {
      channel = target;
      channel.onmessage(settled("A", 3));
      channel.onmessage(attempt("A", 2, "verifying"));
      channel.onmessage(attempt("A", 1, "waiting_browser"));
      channel.onmessage(attempt("old", 9, "verifying"));
      return response.promise;
    });
    const observer = callbacks();
    const port = createSessionAdapter().sessionPort;
    const starting = port.startLogin({ kind: "provider", provider: "google" }, observer);
    response.resolve({ attemptId: "A" });
    await expect(starting).resolves.toEqual({ attemptId: "A" });
    expect(observer.onResult).not.toHaveBeenCalled();
    await vi.runAllTimersAsync();
    expect(observer.onWaitingBrowser).toHaveBeenCalledExactlyOnceWith("A");
    expect(observer.onReturnedToApp).toHaveBeenCalledExactlyOnceWith("A");
    expect(observer.onResult).toHaveBeenCalledExactlyOnceWith({
      ok: true, attemptId: "A", session: { sessionId: "session-1", accountLabel: "A" },
    });
    channel.onmessage(settled("A", 3));
    expect(observer.onResult).toHaveBeenCalledTimes(1);
  });

  it("ignores a cancelled attempt after starting a second one, and detaches on unmount", async () => {
    vi.useFakeTimers();
    const ports: TestChannel[] = [];
    ipc.sessionStartLogin.mockImplementation((_input, target: TestChannel) => {
      ports.push(target);
      return Promise.resolve({ attemptId: ports.length === 1 ? "A" : "B" });
    });
    ipc.sessionGet.mockResolvedValue(session(0, null));
    ipc.sessionSubscribe.mockResolvedValue(null);
    const { sessionPort, sessionControl } = createSessionAdapter();
    const dispose = sessionControl.attach(vi.fn(), vi.fn());
    const first = callbacks();
    const second = callbacks();
    await sessionPort.startLogin({ kind: "provider", provider: "google" }, first);
    await sessionPort.cancelLogin("A");
    expect(ipc.sessionCancelLogin).toHaveBeenCalledExactlyOnceWith({ attemptId: "A" });
    await sessionPort.startLogin({ kind: "provider", provider: "google" }, second);
    await vi.runAllTimersAsync();
    ports[0]!.onmessage(settled("A", 1));
    ports[1]!.onmessage(attempt("B", 1, "waiting_browser"));
    ports[1]!.onmessage(attempt("B", 1, "waiting_browser"));
    expect(first.onResult).not.toHaveBeenCalled();
    expect(second.onWaitingBrowser).toHaveBeenCalledTimes(1);
    dispose();
    ports[1]!.onmessage(settled("B", 2));
    expect(second.onResult).not.toHaveBeenCalled();
  });

  it("maps every login method to its wire shape and delivers code/QR events in order", async () => {
    vi.useFakeTimers();
    let channel!: TestChannel;
    ipc.sessionStartLogin.mockImplementation((_input: { method: unknown }, target: TestChannel) => {
      channel = target;
      return Promise.resolve({ attemptId: "A" });
    });
    const port = createSessionAdapter().sessionPort;
    const methods = [
      { kind: "provider", provider: "facebook" },
      { kind: "password", username: "user@example.invalid", password: "sentinel-pw" },
      { kind: "phone_code", phone: "+0055512345678" },
      { kind: "qr_code" },
    ];
    await port.startLogin({ kind: "provider", provider: "facebook" }, callbacks());
    expect(ipc.sessionStartLogin.mock.calls[0]?.[0]).toEqual({ method: methods[0] });
    await port.startLogin({ kind: "password", username: "user@example.invalid", password: "sentinel-pw" }, callbacks());
    expect(ipc.sessionStartLogin.mock.calls[1]?.[0]).toEqual({ method: methods[1] });
    await port.startLogin({ kind: "phoneCode", phone: "+0055512345678" }, callbacks());
    expect(ipc.sessionStartLogin.mock.calls[2]?.[0]).toEqual({ method: methods[2] });
    const observer = callbacks();
    await port.startLogin({ kind: "qrCode" }, observer);
    expect(ipc.sessionStartLogin.mock.calls[3]?.[0]).toEqual({ method: methods[3] });

    channel.onmessage({ attemptId: "A", seq: 1, kind: "code_sent" });
    channel.onmessage({ attemptId: "A", seq: 2, kind: "qr_ready", svg: "<svg/>", expiresInSecs: 120 });
    channel.onmessage({ attemptId: "A", seq: 3, kind: "waiting_scan" });
    await vi.runAllTimersAsync();
    expect(observer.onCodeSent).toHaveBeenCalledExactlyOnceWith("A");
    expect(observer.onQrReady).toHaveBeenCalledExactlyOnceWith("A", "<svg/>", 120);
    expect(observer.onWaitingScan).toHaveBeenCalledExactlyOnceWith("A");
  });

  it("submits a login code and surfaces a retryable IPC error to the caller (R8)", async () => {
    const port = createSessionAdapter().sessionPort;
    await port.submitLoginCode("A", "123456");
    expect(ipc.sessionSubmitLoginCode).toHaveBeenCalledExactlyOnceWith({ attemptId: "A", code: "123456" });
    ipc.sessionSubmitLoginCode.mockRejectedValueOnce({ code: "auth_denied", messageKey: "auth.rejected", retry: "manual" });
    await expect(port.submitLoginCode("A", "000000")).rejects.toMatchObject({ code: "auth_denied" });
  });

  it("merges snapshot and get, pauses deltas at gaps, and invalidates refresh after disposal", async () => {
    const initial = deferred<ReturnType<typeof session>>();
    const resync = deferred<ReturnType<typeof session>>();
    const late = deferred<ReturnType<typeof session>>();
    ipc.sessionGet.mockReset()
      .mockReturnValueOnce(initial.promise)
      .mockReturnValueOnce(resync.promise)
      .mockReturnValueOnce(late.promise);
    let channel!: TestChannel;
    ipc.sessionSubscribe.mockImplementation((target: TestChannel) => {
      channel = target;
      return Promise.resolve(null);
    });
    const { sessionControl } = createSessionAdapter();
    const views: Array<[number, string | null]> = [];
    const errors = vi.fn();
    const detach = sessionControl.attach((value) => views.push([value.revision, value.sessionId]), errors);
    channel.onmessage(session(1, "A", "snapshot"));
    channel.onmessage(session(3, "B"));
    channel.onmessage(session(4, null));
    channel.onmessage(session(0, "old", "snapshot"));
    expect(views).toEqual([[1, "A"]]);
    initial.resolve(session(1, "A"));
    await vi.waitFor(() => expect(ipc.sessionGet).toHaveBeenCalledTimes(2));
    channel.onmessage(session(2, null));
    channel.onmessage(session(3, "B"));
    expect(views).toEqual([[1, "A"]]);
    resync.resolve(session(3, "B"));
    await vi.waitFor(() => expect(views).toEqual([[1, "A"], [3, "B"], [4, null]]));
    channel.onmessage(session(3, "B"));
    channel.onmessage(session(6, "C"));
    expect(ipc.sessionGet).toHaveBeenCalledTimes(3);
    detach();
    late.resolve(session(6, "C"));
    channel.onmessage(session(7, "D"));
    await Promise.resolve();
    expect(views).toEqual([[1, "A"], [3, "B"], [4, null]]);
    expect(errors).not.toHaveBeenCalled();
    await sessionControl.retryLogout(4);
    expect(ipc.sessionLogout).toHaveBeenCalledExactlyOnceWith({ retryRevision: 4 });
  });

  it.each(["success", "failure"] as const)("shares a gap read with Drive resync and settles old %s safely", async (outcome) => {
    const initial = session(1, "A", "snapshot");
    let release!: (result: ReturnType<typeof session>) => void;
    let fail!: (error: unknown) => void;
    const pending = new Promise<ReturnType<typeof session>>((resolve, reject) => { release = resolve; fail = reject; });
    ipc.sessionGet.mockReset().mockResolvedValueOnce(initial).mockReturnValueOnce(pending);
    let channel!: TestChannel;
    ipc.sessionSubscribe.mockImplementation((target: TestChannel) => {
      channel = target;
      return Promise.resolve(null);
    });
    const { sessionControl } = createSessionAdapter();
    const projection = vi.fn();
    const errors = vi.fn();
    const detach = sessionControl.attach(projection, errors);
    await vi.waitFor(() => expect(projection).toHaveBeenCalledTimes(1));
    channel.onmessage(session(3, "A"));
    const requested = sessionControl.resync("A");
    expect(ipc.sessionGet).toHaveBeenCalledTimes(2);
    channel.onmessage(session(4, "B", "snapshot"));
    if (outcome === "success") release(session(5, "A"));
    else fail("stale");
    await expect(requested).resolves.toBeUndefined();
    expect(projection).toHaveBeenLastCalledWith(expect.objectContaining({ sessionId: "B" }));
    expect(projection).toHaveBeenCalledTimes(2);
    expect(errors).not.toHaveBeenCalled();
    const repeated = vi.fn().mockResolvedValue(session(4, "B"));
    ipc.sessionGet.mockImplementation(repeated);
    await sessionControl.resync("B");
    expect(repeated).toHaveBeenCalledTimes(1);
    expect(projection).toHaveBeenCalledTimes(2);
    detach();
  });
});
