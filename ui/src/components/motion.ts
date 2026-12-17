import { formatFixed } from "../domain/format";

/**
 * Checks whether reduced motion is active via standard media query or root attribute.
 */
/** Shared JS motion timings (ms), mirroring the `--motion-duration-*` tokens (R20). */
export const DURATION = {
  fast: 140,
  normal: 220,
  slow: 300,
  exit: 154,
  coverCrossfade: 160,
  reduced: 120,
  popoverExit: 100,
  viewSwitch: 200,
} as const;

export type MotionDuration = keyof typeof DURATION;

/** Shared easing curves; `standard` and `exit` mirror `--motion-ease-*`. */
export const EASE = {
  standard: "cubic-bezier(0.2, 0, 0, 1)",
  exit: "cubic-bezier(0.3, 0, 1, 1)",
  reduced: "ease-out",
} as const;

export type AnimateOptions = Omit<KeyframeAnimationOptions, "duration" | "easing"> & {
  duration?: MotionDuration | number;
  easing?: string;
  /** Override reduced-motion detection (defaults to `isReducedMotionActive()`). */
  reduced?: boolean;
};

export function resolveDuration(
  duration: MotionDuration | number | undefined,
  reduced = false,
): number {
  if (reduced) return DURATION.reduced;
  if (duration === undefined) return DURATION.normal;
  return typeof duration === "number" ? duration : DURATION[duration];
}

/**
 * Runs one Web Animation with shared tokens: named durations and easings resolve
 * here, and reduced motion collapses to `DURATION.reduced` with `EASE.reduced`.
 * Returns null when the element (or test environment) cannot animate.
 */
export function animate(
  element: Element | null | undefined,
  keyframes: Keyframe[] | PropertyIndexedKeyframes,
  options: AnimateOptions = {},
): Animation | null {
  if (!element || typeof element.animate !== "function") return null;
  const { duration, easing, reduced: reducedOption, ...rest } = options;
  const reduced = reducedOption ?? isReducedMotionActive();
  return element.animate(keyframes, {
    ...rest,
    duration: resolveDuration(duration, reduced),
    easing: reduced ? EASE.reduced : (easing ?? EASE.standard),
    fill: rest.fill ?? "both",
  });
}

export function isReducedMotionActive(): boolean {
  if (typeof document !== "undefined" && document.documentElement.dataset.reducedMotion === "true") {
    return true;
  }
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  }
  return false;
}

/**
 * Samples a damped harmonic spring (mass = 1) into a CSS linear() easing curve,
 * matching the Figma / HTML motion prototype parameters.
 */
export function createSpringEasing(stiffness: number, damping: number, steps = 36): string {
  const w0 = Math.sqrt(stiffness);
  const zeta = damping / (2 * w0);
  const settledSec = Math.min(0.65, 4.2 / Math.max(1, zeta * w0));
  const points: string[] = [];

  for (let i = 0; i <= steps; i += 1) {
    const t = (i / steps) * settledSec;
    let value: number;
    if (zeta < 1) {
      const wd = w0 * Math.sqrt(1 - zeta * zeta);
      const decay = Math.exp(-zeta * w0 * t);
      value = 1 - decay * (Math.cos(wd * t) + ((zeta * w0) / wd) * Math.sin(wd * t));
    } else {
      const decay = Math.exp(-w0 * t);
      value = 1 - decay * (1 + w0 * t);
    }
    points.push(formatFixed(value, 4));
  }
  return `linear(${points.join(",")})`;
}

export const SPRING_GLASS_EASING = createSpringEasing(320, 28);
/** M-04 sidebar indicator (AD-07): ζ≈0.84 → ~0.7% overshoot, played over 300 ms (≤3%, ≤320 ms). */
export const SPRING_INDICATOR_EASING = createSpringEasing(360, 32);
export const INDICATOR_DURATION_MS = 300;
// View-toggle spring: retained bouncy family, damped to the UI-R55 <=3% sampled overshoot bound.
export const SPRING_BOUNCY_EASING = createSpringEasing(158, 20);
export const SPRING_SNAPPY_EASING = createSpringEasing(420, 38);

// UI-R68b: one non-overshooting view-switch motion shared by every page. No
// scale: transform-origin centres a tall list, which pushed it up off-screen.
export const VIEW_SWITCH_KEYFRAMES: Keyframe[] = [
  { opacity: 0.65, transform: "translateY(6px)" },
  { opacity: 1, transform: "translateY(0)" },
];
export const VIEW_SWITCH_REDUCED_KEYFRAMES: Keyframe[] = [{ opacity: 0.78 }, { opacity: 1 }];
export const VIEW_SWITCH_OPTIONS: KeyframeAnimationOptions = {
  duration: DURATION.viewSwitch,
  easing: EASE.standard,
};

type NativeDialogExit = {
  animation: Animation | undefined;
  generation: number;
};

const nativeDialogExits = new WeakMap<HTMLDialogElement, NativeDialogExit>();

function showNativeDialogModal(dialog: HTMLDialogElement): void {
  if (dialog.open) {
    dialog.close();
  }
  if (typeof dialog.showModal === "function") dialog.showModal();
  else dialog.setAttribute("open", "");
}

/**
 * Opens a native dialog, interrupting its pending visual exit if it is reopened
 * before the exit completes. Returns true when it opened or resumed the dialog.
 */
export function openNativeDialogAnimated(
  dialog: HTMLDialogElement | null,
  focusTarget: HTMLElement | null,
): boolean {
  if (!dialog) return false;

  const exiting = nativeDialogExits.get(dialog);
  if (exiting) {
    // Preserve the in-flight exit frame so the modal resumes from its current visual state.
    try {
      exiting.animation?.commitStyles?.();
    } catch {
      // commitStyles is optional in test and older browser environments.
    }
    exiting.generation += 1;
    exiting.animation?.cancel();
    nativeDialogExits.delete(dialog);
    dialog.inert = false;
    dialog.style.pointerEvents = "";
    showNativeDialogModal(dialog);
    focusTarget?.focus({ preventScroll: true });
    return true;
  }

  if (dialog.open) return false;
  showNativeDialogModal(dialog);
  focusTarget?.focus({ preventScroll: true });
  return true;
}

/**
 * Leaves the native modal top layer before playing its visual exit so that a
 * closing dialog cannot retain focus or consume input intended for the page.
 */
export function closeNativeDialogAnimated(
  dialog: HTMLDialogElement | null,
  restoreTarget: HTMLElement | null,
  onFinish: () => void,
): void {
  if (!dialog) {
    onFinish();
    return;
  }

  const exiting = nativeDialogExits.get(dialog);
  if (exiting) return;

  const close = () => {
    if (typeof dialog.close === "function") dialog.close();
    else dialog.removeAttribute("open");
  };
  close();
  dialog.inert = true;
  dialog.style.pointerEvents = "none";
  if (dialog.show) dialog.show();
  else dialog.setAttribute("open", "");
  if (restoreTarget?.isConnected) restoreTarget.focus({ preventScroll: true });

  const state: NativeDialogExit = { animation: undefined, generation: 0 };
  nativeDialogExits.set(dialog, state);
  const generation = state.generation;
  const reduced = isReducedMotionActive();
  const exit = dialog.animate?.(
    reduced ? [{ opacity: 1 }, { opacity: 0 }] : [{ opacity: 1, transform: "scale(1)" }, { opacity: 0, transform: "scale(0.98)" }],
    { duration: reduced ? DURATION.reduced : DURATION.coverCrossfade, easing: EASE.exit, fill: "both" },
  );
  state.animation = exit;
  const finish = () => {
    if (nativeDialogExits.get(dialog) !== state || state.generation !== generation) return;
    nativeDialogExits.delete(dialog);
    close();
    dialog.inert = false;
    dialog.style.pointerEvents = "";
    onFinish();
  };
  if (!exit) {
    finish();
    return;
  }
  exit.finished.then(finish).catch(() => undefined);
}

const ANIMATED_STYLE_PROPS = ["transform", "opacity", "clipPath"] as const;

function clearAnimatedInlineStyles(element: HTMLElement): void {
  for (const prop of ANIMATED_STYLE_PROPS) {
    element.style[prop] = "";
  }
}

/** Entry motion for notice/popover surfaces: transform+fade in, opacity-only under reduced motion. */
// reuse-ignore: UIF R20 shared surface-entry helper consumed by Toast, BatchResultNotice and DatePickerPopover; not a duplicate of Toast
export function runSurfaceEnterAnimation(
  element: HTMLElement | null,
  activeRef: { current: Animation | null },
  keyframes: Keyframe[],
  duration: MotionDuration,
  reducedKeyframes: Keyframe[] = [{ opacity: 0 }, { opacity: 1 }],
): void {
  runInterruptibleAnimation(element, activeRef, keyframes, reducedKeyframes, {
    duration: DURATION[duration],
    easing: EASE.standard,
  });
}

/**
 * Runs an interruptible Web Animation on an element.
 * Commits current computed styles on live interruption so the next animation continues
 * smoothly from the mid-flight state, then clears temporary inline styles on completion.
 */
export function runInterruptibleAnimation(
  element: HTMLElement | null,
  activeRef: { current: Animation | null },
  keyframes: Keyframe[],
  reducedKeyframes: Keyframe[],
  options: KeyframeAnimationOptions,
): void {
  if (!element || typeof element.animate !== "function") {
    return;
  }

  const reduced = isReducedMotionActive();
  const prev = activeRef.current;
  const isPrevLive = prev !== null && (prev.playState === "running" || prev.pending);
  // Clear activeRef before cancelling prev so prev's oncancel knows it was superseded
  activeRef.current = null;

  let selectedFrames: Keyframe[];
  if (isPrevLive && !reduced) {
    try {
      prev.commitStyles?.();
    } catch {
      // Ignore environments where commitStyles is unsupported
    }
    prev.cancel();
    const targetFrame = keyframes[keyframes.length - 1];
    selectedFrames = targetFrame ? [targetFrame] : keyframes;
  } else {
    prev?.cancel();
    clearAnimatedInlineStyles(element);
    selectedFrames = reduced ? reducedKeyframes : keyframes;
  }

  const anim = element.animate(selectedFrames, {
    duration: reduced ? DURATION.reduced : options.duration,
    easing: reduced ? "ease-out" : options.easing,
    fill: "both",
  });

  activeRef.current = anim;

  const finalize = () => {
    if (activeRef.current !== anim) {
      return;
    }
    activeRef.current = null;
    anim.cancel();
    clearAnimatedInlineStyles(element);
  };

  anim.onfinish = finalize;
  anim.oncancel = () => {
    if (activeRef.current !== anim) {
      return;
    }
    activeRef.current = null;
    clearAnimatedInlineStyles(element);
  };
  anim.finished?.then(finalize).catch(() => undefined);
}
