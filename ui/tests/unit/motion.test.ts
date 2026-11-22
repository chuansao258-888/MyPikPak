import { afterEach, describe, expect, it, vi } from "vitest";
import { runInterruptibleAnimation } from "../../src/components/motion";

interface FakeAnimationControl {
  anim: Animation;
  resolveFinished: () => void;
  rejectFinished: () => void;
  setPlayState: (state: AnimationPlayState) => void;
}

function createFakeAnimation(onCommit?: () => void, onCancel?: () => void): FakeAnimationControl {
  let resolveFinished!: () => void;
  let rejectFinished!: (reason?: unknown) => void;
  const finished = new Promise<Animation>((res, rej) => {
    resolveFinished = () => res(anim);
    rejectFinished = rej;
  });
  let playState: AnimationPlayState = "running";

  const anim = {
    get playState() {
      return playState;
    },
    pending: false,
    finished,
    onfinish: null as ((this: Animation, ev: AnimationPlaybackEvent) => unknown) | null,
    oncancel: null as ((this: Animation, ev: AnimationPlaybackEvent) => unknown) | null,
    commitStyles: vi.fn(() => {
      onCommit?.();
    }),
    cancel: vi.fn(() => {
      playState = "idle";
      onCancel?.();
      anim.oncancel?.call(anim, {} as AnimationPlaybackEvent);
    }),
  } as unknown as Animation;

  return {
    anim,
    resolveFinished: () => {
      playState = "finished";
      resolveFinished();
    },
    rejectFinished: () => {
      playState = "idle";
      rejectFinished(new Error("cancelled"));
    },
    setPlayState: (next) => {
      playState = next;
    },
  };
}

describe("interruptible WAAPI motion runner (FE-01-IR-01 / FE-AC-08)", () => {
  afterEach(() => {
    delete document.documentElement.dataset.reducedMotion;
  });

  it("commits live mid-flight styles, continues from committed state with a single target keyframe, and clears inline styles on finish", async () => {
    const el = document.createElement("div");
    const activeRef: { current: Animation | null } = { current: null };

    const first = createFakeAnimation(() => {
      el.style.opacity = "0.750153";
      el.style.transform = "translateY(7.14px) scale(0.991)";
    });
    const second = createFakeAnimation();

    const animateSpy = vi
      .fn<HTMLElement["animate"]>()
      .mockReturnValueOnce(first.anim)
      .mockReturnValueOnce(second.anim);
    el.animate = animateSpy;

    const fullFrames: Keyframe[] = [
      { opacity: 0.72, transform: "translateY(8px) scale(0.99)" },
      { opacity: 1, transform: "translateY(0) scale(1)" },
    ];
    const reducedFrames: Keyframe[] = [{ opacity: 0.78 }, { opacity: 1 }];

    // Start first animation
    runInterruptibleAnimation(el, activeRef, fullFrames, reducedFrames, {
      duration: 320,
      easing: "ease-out",
    });
    expect(activeRef.current).toBe(first.anim);
    expect(animateSpy).toHaveBeenNthCalledWith(
      1,
      fullFrames,
      expect.objectContaining({ duration: 320, fill: "both" }),
    );

    // Interrupt mid-flight while first is still running
    runInterruptibleAnimation(el, activeRef, fullFrames, reducedFrames, {
      duration: 320,
      easing: "ease-out",
    });

    expect(first.anim.commitStyles).toHaveBeenCalledTimes(1);
    expect(first.anim.cancel).toHaveBeenCalledTimes(1);
    expect(animateSpy).toHaveBeenNthCalledWith(
      2,
      [{ opacity: 1, transform: "translateY(0) scale(1)" }],
      expect.objectContaining({ duration: 320, fill: "both" }),
    );
    expect(activeRef.current).toBe(second.anim);

    // Complete second animation -> must cancel fill and wipe inline styles
    second.resolveFinished();
    await second.anim.finished;

    expect(second.anim.cancel).toHaveBeenCalledTimes(1);
    expect(activeRef.current).toBeNull();
    expect(el.style.opacity).toBe("");
    expect(el.style.transform).toBe("");
    expect(el.style.clipPath).toBe("");
  });

  it("clears stale inline transforms when interrupted under reduced-motion mode", async () => {
    const el = document.createElement("div");
    el.style.opacity = "0.75";
    el.style.transform = "translateY(7.14px)";
    const activeRef: { current: Animation | null } = { current: null };

    const first = createFakeAnimation();
    const second = createFakeAnimation();
    const animateSpy = vi
      .fn<HTMLElement["animate"]>()
      .mockReturnValueOnce(first.anim)
      .mockReturnValueOnce(second.anim);
    el.animate = animateSpy;

    const fullFrames: Keyframe[] = [
      { opacity: 0.72, transform: "translateY(8px) scale(0.99)" },
      { opacity: 1, transform: "translateY(0) scale(1)" },
    ];
    const reducedFrames: Keyframe[] = [{ opacity: 0.78 }, { opacity: 1 }];

    runInterruptibleAnimation(el, activeRef, fullFrames, reducedFrames, {
      duration: 320,
      easing: "ease-out",
    });

    document.documentElement.dataset.reducedMotion = "true";
    runInterruptibleAnimation(el, activeRef, fullFrames, reducedFrames, {
      duration: 320,
      easing: "ease-out",
    });

    expect(first.anim.commitStyles).not.toHaveBeenCalled();
    expect(el.style.transform).toBe("");
    expect(animateSpy).toHaveBeenNthCalledWith(
      2,
      reducedFrames,
      expect.objectContaining({ duration: 120, easing: "ease-out", fill: "both" }),
    );

    second.resolveFinished();
    await second.anim.finished;
    expect(el.style.opacity).toBe("");
    expect(el.style.transform).toBe("");
  });

  it("clears inline styles when externally cancelled (e.g., component unmount)", () => {
    const el = document.createElement("div");
    const activeRef: { current: Animation | null } = { current: null };
    const anim = createFakeAnimation();
    el.animate = vi.fn().mockReturnValue(anim.anim);

    runInterruptibleAnimation(
      el,
      activeRef,
      [
        { opacity: 0.72, transform: "translateY(8px)" },
        { opacity: 1, transform: "translateY(0)" },
      ],
      [{ opacity: 0.78 }, { opacity: 1 }],
      { duration: 320, easing: "ease-out" },
    );
    el.style.opacity = "0.8";
    el.style.transform = "translateY(4px)";

    activeRef.current?.cancel();
    expect(activeRef.current).toBeNull();
    expect(el.style.opacity).toBe("");
    expect(el.style.transform).toBe("");
  });
});
