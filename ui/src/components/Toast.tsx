import { useEffect, useRef } from "react";
import { Icon, type IconName } from "./Icon";
import { isReducedMotionActive, runInterruptibleAnimation } from "./motion";

export interface ToastProps {
  message: string;
  icon?: IconName;
  onDone: () => void;
}

const VISIBLE_MS = 1600;
const EXIT_MS = 160;

/**
 * DESIGN-PREF-33 ✓ capsule: bottom-center, role="status", auto-dismisses after ~1.6 s.
 */
export function Toast({ message, icon = "check", onDone }: ToastProps) {
  const host = useRef<HTMLDivElement>(null);
  const anim = useRef<Animation | null>(null);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;

  useEffect(() => {
    const reduced = isReducedMotionActive();
    runInterruptibleAnimation(
      host.current,
      anim,
      [
        { opacity: 0, transform: "translateY(8px)" },
        { opacity: 1, transform: "translateY(0)" },
      ],
      [{ opacity: 0.9 }, { opacity: 1 }],
      { duration: 180, easing: "cubic-bezier(0.2, 0, 0, 1)" },
    );
    const timer = window.setTimeout(() => {
      const exit = host.current?.animate?.(
        reduced
          ? [{ opacity: 0 }]
          : [{ opacity: 1, transform: "translateY(0)" }, { opacity: 0, transform: "translateY(8px)" }],
        { duration: reduced ? 120 : EXIT_MS, easing: "cubic-bezier(0.3, 0, 1, 1)", fill: "both" },
      );
      if (!exit) {
        onDoneRef.current();
        return;
      }
      exit.finished?.then(() => onDoneRef.current()).catch(() => undefined);
    }, VISIBLE_MS);
    return () => {
      window.clearTimeout(timer);
      anim.current?.cancel();
    };
  }, []);

  return (
    <div ref={host} className={`mp-toast mp-glass${icon === "alert" ? " mp-toast--error" : ""}`} role="status">
      <Icon name={icon} size={18} />
      <span>{message}</span>
    </div>
  );
}
