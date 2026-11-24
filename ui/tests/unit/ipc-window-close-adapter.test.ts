import { afterEach, describe, expect, it, vi } from "vitest";
import { createWindowCloseAdapter } from "../../src/ipc/windowCloseAdapter";

const commands = vi.hoisted(() => ({
  windowAckCloseRequest: vi.fn().mockResolvedValue(null),
  windowConfirmClose: vi.fn().mockResolvedValue(null),
  windowCancelClose: vi.fn().mockResolvedValue(null),
}));
const currentWindow = vi.hoisted(() => ({ listen: vi.fn() }));

vi.mock("../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({ getCurrentWebviewWindow: () => currentWindow }));

afterEach(() => vi.clearAllMocks());

describe("window close adapter", () => {
  it("validates event payloads and safely unlistens before listen resolves", async () => {
    let resolveListen!: (unlisten: () => void) => void;
    const unlisten = vi.fn();
    currentWindow.listen.mockReturnValueOnce(new Promise((resolve) => { resolveListen = resolve; }));
    const received = vi.fn();
    const unsubscribe = createWindowCloseAdapter().windowClosePort.subscribe(received);
    unsubscribe();
    resolveListen(unlisten);
    await Promise.resolve();
    expect(unlisten).toHaveBeenCalledOnce();
    expect(received).not.toHaveBeenCalled();
  });

  it("delivers only valid current-window close requests and converts command errors", async () => {
    let handler!: (event: { payload: unknown }) => void;
    const unlisten = vi.fn();
    currentWindow.listen.mockImplementationOnce((_name, callback) => {
      handler = callback;
      return Promise.resolve(unlisten);
    });
    const received = vi.fn();
    const port = createWindowCloseAdapter().windowClosePort;
    port.subscribe(received);
    await Promise.resolve();
    handler({ payload: { generation: 0, activeCount: 1 } });
    handler({ payload: { generation: 2, activeCount: -1 } });
    handler({ payload: { generation: 2, activeCount: 3 } });
    expect(received).toHaveBeenCalledExactlyOnceWith({ generation: 2, activeCount: 3 });

    commands.windowConfirmClose.mockRejectedValueOnce({
      code: "stale_request", messageKey: "ipc.stale_request", retry: "none",
    });
    await expect(port.confirm(2)).rejects.toMatchObject({ code: "stale_request" });
    expect(commands.windowConfirmClose).toHaveBeenCalledExactlyOnceWith({ generation: 2 });
  });
});
