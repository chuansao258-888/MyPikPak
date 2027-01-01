const RESTORE_IDLE_MS = 2000;
const RESTORE_LIMIT_MS = 15_000;
const STABLE_FRAMES = 5;

export type ScrollRestoreClock = {
  startedAt: number;
  lastProgressAt: number;
  progressKey: string;
};

export function watchScrollRestore({ scroll, top, clock, isCurrent, isReady, readProgress, finish, cancel }: {
  scroll: HTMLElement;
  top: number;
  clock: ScrollRestoreClock;
  isCurrent: () => boolean;
  isReady: () => boolean;
  readProgress: () => { key: string; busy: boolean };
  finish: () => void;
  cancel: () => void;
}): () => void {
  let frame: number | null = null;
  let stopped = false;
  let stable = 0;
  let previousHeight = -1;
  let previousTop = -1;
  const events = ["wheel", "touchstart", "pointerdown", "keydown"] as const;
  const cleanup = () => {
    stopped = true;
    if (frame !== null) cancelAnimationFrame(frame);
    for (const event of events) scroll.removeEventListener(event, onUserInput);
  };
  const onUserInput = () => {
    cancel();
    cleanup();
  };
  const noteProgress = (now: number) => {
    const { key, busy } = readProgress();
    if (key !== clock.progressKey) {
      clock.progressKey = key;
      clock.lastProgressAt = now;
    }
    // A request still in flight is list progress even when one page takes longer than the idle bound.
    if (busy) clock.lastProgressAt = now;
  };
  const targetTop = (ready: boolean) => {
    const measured = scroll.scrollHeight > 0 && scroll.clientHeight > 0;
    const maxTop = Math.max(0, scroll.scrollHeight - scroll.clientHeight);
    // BRW-B16.3: clamp only after the scroller has a real size, so an unmeasured list is not taken for a short one.
    return ready && measured && top > maxTop ? maxTop : top;
  };
  for (const event of events) scroll.addEventListener(event, onUserInput, { passive: true });
  const apply = () => {
    frame = null;
    if (stopped || !scroll.isConnected || !isCurrent()) { cleanup(); return; }
    const ready = isReady();
    const target = targetTop(ready);
    if (scroll.scrollTop !== target) scroll.scrollTop = target;
    const now = performance.now();
    noteProgress(now);
    // LC-143: end 2 s after the last list progress, and in any case 15 s after the start.
    if (now - clock.startedAt >= RESTORE_LIMIT_MS || now - clock.lastProgressAt >= RESTORE_IDLE_MS) {
      finish();
      cleanup();
      return;
    }
    const height = scroll.scrollHeight;
    const position = scroll.scrollTop;
    if (ready && height === previousHeight && position === previousTop && Math.abs(position - target) <= 1) stable += 1;
    else stable = 0;
    previousHeight = height;
    previousTop = position;
    if (stable >= STABLE_FRAMES) { finish(); cleanup(); return; }
    frame = requestAnimationFrame(apply);
  };
  apply();
  return cleanup;
}
