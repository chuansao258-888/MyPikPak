import { afterEach, expect, it, vi } from "vitest";
import { watchScrollRestore } from "../../src/features/files/hooks/watchScrollRestore";

function setup(top = 500) {
  const scroll = document.createElement("div");
  document.body.append(scroll);
  let height = 1000, position = 0, now = 0, ready = false, busy = false, progressKey = "0";
  let callback: FrameRequestCallback | undefined;
  Object.defineProperties(scroll, {
    scrollHeight: { get: () => height },
    clientHeight: { get: () => 100 },
    scrollTop: { get: () => position, set: (value: number) => { position = value; } },
  });
  vi.spyOn(performance, "now").mockImplementation(() => now);
  vi.stubGlobal("requestAnimationFrame", (next: FrameRequestCallback) => { callback = next; return 1; });
  vi.stubGlobal("cancelAnimationFrame", () => { callback = undefined; });
  const finish = vi.fn(), cancel = vi.fn();
  const clock = { startedAt: 0, lastProgressAt: 0, progressKey: "" };
  const stop = watchScrollRestore({
    scroll, top, clock, isCurrent: () => true, isReady: () => ready,
    readProgress: () => ({ key: progressKey, busy }), finish, cancel,
  });
  const frame = () => { const next = callback; callback = undefined; now += 16; next?.(now); };
  return {
    scroll, finish, cancel, stop, frame, clock,
    setReady: (value: boolean) => { ready = value; },
    setBusy: (value: boolean) => { busy = value; },
    setProgress: (value: string) => { progressKey = value; },
    setHeight: (value: number) => { height = value; },
    setPosition: (value: number) => { position = value; },
    advance: (ms: number) => { now += ms; },
  };
}

afterEach(() => { document.body.replaceChildren(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it("lc143_restore_waits_until_the_list_has_settled", () => {
  const t = setup();
  for (let i = 0; i < 40; i++) t.frame();
  expect(t.finish).not.toHaveBeenCalled();
  t.setReady(true);
  for (let i = 0; i < 6; i++) t.frame();
  expect(t.finish).toHaveBeenCalledOnce();
  t.stop();
});

it("lc143_restore_survives_a_late_measure", () => {
  const t = setup();
  t.setReady(true);
  for (let i = 0; i < 4; i++) t.frame();
  t.setHeight(800);
  t.setPosition(200);
  t.frame();
  expect(t.scroll.scrollTop).toBe(500);
  expect(t.finish).not.toHaveBeenCalled();
  for (let i = 0; i < 5; i++) t.frame();
  expect(t.finish).toHaveBeenCalledOnce();
  t.stop();
});

it("lc143_restore_ends_with_the_user", () => {
  for (const event of ["wheel", "touchstart", "pointerdown", "keydown"]) {
    const t = setup();
    t.scroll.dispatchEvent(new Event(event));
    t.setPosition(100);
    t.frame();
    expect(t.cancel).toHaveBeenCalledOnce();
    expect(t.scroll.scrollTop).toBe(100);
    t.stop();
  }
});

it("lc143_restore_of_a_shorter_list_ends", () => {
  const t = setup(2000);
  t.setReady(true);
  for (let i = 0; i < 6; i++) t.frame();
  expect(t.scroll.scrollTop).toBe(900);
  expect(t.finish).toHaveBeenCalledOnce();
  t.stop();
});

it("lc143_restore_waits_while_pages_still_arrive", () => {
  const t = setup();
  t.setBusy(true);
  for (let page = 0; page < 10; page++) {
    t.setProgress(`page-${page}`);
    t.setHeight(400 + page * 80);
    t.setPosition(120);
    t.advance(500);
    t.frame();
    expect(t.scroll.scrollTop).toBe(500);
    expect(t.finish).not.toHaveBeenCalled();
  }
  t.setBusy(false);
  t.setReady(true);
  t.setHeight(1000);
  for (let i = 0; i < 6; i++) t.frame();
  expect(t.scroll.scrollTop).toBe(500);
  expect(t.finish).toHaveBeenCalledOnce();
  t.stop();
});
