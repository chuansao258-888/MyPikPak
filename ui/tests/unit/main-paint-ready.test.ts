import { describe, expect, it, vi } from "vitest";
import { createMainPaintAnnouncer } from "../../src/ipc/mainPaint";

// DSK-START-01 (PV2-P06): the login/workspace entry signals the host exactly
// once, after the double rAF of its first render (incl. the failure render).
describe("createMainPaintAnnouncer", () => {
  function frameQueue() {
    let nextId = 1;
    const frames = new Map<number, FrameRequestCallback>();
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      const id = nextId++;
      frames.set(id, callback);
      return id;
    });
    const flush = () => {
      const queued = [...frames.entries()];
      frames.clear();
      for (const [, cb] of queued) cb(performance.now());
    };
    return { flush, unstub: () => vi.unstubAllGlobals() };
  }

  it("calls window_main_ready once after the double rAF, even if announced repeatedly", async () => {
    const { flush, unstub } = frameQueue();
    try {
      const invoke = vi.fn(async () => null);
      const announce = createMainPaintAnnouncer(invoke);
      announce();
      announce();
      expect(invoke).not.toHaveBeenCalled();
      flush();
      expect(invoke).not.toHaveBeenCalled();
      flush();
      await Promise.resolve();
      expect(invoke).toHaveBeenCalledTimes(1);
      announce();
      flush();
      flush();
      await Promise.resolve();
      expect(invoke).toHaveBeenCalledTimes(1);
    } finally {
      unstub();
    }
  });

  it("swallows a rejected ready (bootstrap-failure render path)", async () => {
    const { flush, unstub } = frameQueue();
    try {
      const invoke = vi.fn(() =>
        Promise.reject({ code: "permission_denied" }),
      ) as unknown as ReturnType<typeof vi.fn>;
      const announce = createMainPaintAnnouncer(invoke);
      announce();
      flush();
      flush();
      // The announcer attaches its own catch (no unhandled rejection); the
      // ready fired exactly once.
      await (invoke.mock.results[0]?.value as Promise<unknown>).catch(() => undefined);
      expect(invoke).toHaveBeenCalledTimes(1);
    } finally {
      unstub();
    }
  });
});
