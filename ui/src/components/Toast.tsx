import { useEffect, useRef, useState } from "react";
import { Button } from "./Button";
import type { IconName } from "./Icon";
import { NoticeCard } from "./NoticeCard";
import { BATCH_NOTICE_OPENED } from "./noticeSlot";
import { DURATION, EASE, isReducedMotionActive, runSurfaceEnterAnimation } from "./motion";

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastProps {
  message: string;
  icon?: IconName;
  /** At most one action (§9 T2), e.g. 撤销 / 查看. */
  action?: ToastAction;
  onDone: () => void;
  /** A new value restarts the countdown (same toast published again) without replaying the entrance. */
  renewal?: number;
}

export interface FeedbackToastHostItem {
  key: number;
  message: string;
  /** "info": something has started; the check stands for what is done. */
  tone?: string;
  icon?: IconName;
  action?: ToastAction;
  renewal?: number;
}

export interface FeedbackToastHostProps {
  item: FeedbackToastHostItem | null;
  onDone: () => void;
}

/**
 * R17 / UIF-04: the single transient host consumed by `FeedbackProvider`.
 * Keeping the `<Toast>` element in this module preserves the guard's rule that
 * only the toast host renders a toast.
 */
export function FeedbackToastHost({ item, onDone }: FeedbackToastHostProps) {
  if (!item) return null;
  return (
    <Toast
      key={item.key}
      message={item.message}
      icon={item.icon ?? (item.tone === "info" ? "info" : "check")}
      action={item.action}
      renewal={item.renewal}
      onDone={onDone}
    />
  );
}

/** OQ-01 (user 2026-11-24): transient success stays 4 s and pauses while hovered or focused. */
export const TOAST_VISIBLE_MS = 4000;

/**
 * §9 T2 capsule: one line, leading icon chip + result + optional action, bottom-centre, role="status".
 * The countdown pauses on hover and on focus-within so the action stays reachable by mouse and keyboard.
 * FB-21 option A (user 2026-12-19): visuals come from the shared NoticeCard surface.
 */
export function Toast({ message, icon = "check", action, onDone, renewal = 0 }: ToastProps) {
  const host = useRef<HTMLDivElement>(null);
  const anim = useRef<Animation | null>(null);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;
  const [held, setHeld] = useState(0);
  const remaining = useRef(TOAST_VISIBLE_MS);
  const startedAt = useRef(0);
  const exitAnim = useRef<Animation | null>(null);
  const lastRenewal = useRef(renewal);

  useEffect(() => {
    const doc = host.current?.ownerDocument;
    const dismiss = () => onDoneRef.current();
    doc?.addEventListener(BATCH_NOTICE_OPENED, dismiss);
    return () => doc?.removeEventListener(BATCH_NOTICE_OPENED, dismiss);
  }, []);

  useEffect(() => {
    runSurfaceEnterAnimation(
      host.current,
      anim,
      [
        { opacity: 0, transform: "translateY(8px)" },
        { opacity: 1, transform: "translateY(0)" },
      ],
      "normal",
      [{ opacity: 0.9 }, { opacity: 1 }],
    );
    return () => anim.current?.cancel();
  }, []);

  useEffect(() => {
    if (held > 0) return undefined;
    if (lastRenewal.current !== renewal) {
      lastRenewal.current = renewal;
      remaining.current = TOAST_VISIBLE_MS;
      exitAnim.current?.cancel();
    }
    startedAt.current = Date.now();
    const timer = window.setTimeout(() => {
      const reduced = isReducedMotionActive();
      const exit = host.current?.animate?.(
        reduced
          ? [{ opacity: 0 }]
          : [{ opacity: 1, transform: "translateY(0)" }, { opacity: 0, transform: "translateY(8px)" }],
        { duration: reduced ? DURATION.reduced : DURATION.exit, easing: EASE.exit, fill: "both" },
      );
      exitAnim.current = exit ?? null;
      if (!exit) {
        onDoneRef.current();
        return;
      }
      exit.finished?.then(() => { if (exitAnim.current === exit) onDoneRef.current(); }).catch(() => undefined);
    }, remaining.current);
    return () => {
      window.clearTimeout(timer);
      remaining.current = Math.max(0, remaining.current - (Date.now() - startedAt.current));
    };
  }, [held, renewal]);

  const hold = () => setHeld((value) => value + 1);
  const release = () => setHeld((value) => Math.max(0, value - 1));

  const isError = icon === "alert";
  return (
    <NoticeCard
      ref={host}
      tone={isError ? "error" : icon === "info" ? "info" : "success"}
      icon={icon}
      message={<span className="mp-toast-text">{message}</span>}
      className={`mp-toast${isError ? " mp-toast--error" : ""}`}
      role="status"
      action={action ? (
        <Button variant="secondary" size="sm" onClick={() => { action.onClick(); onDoneRef.current(); }}>{action.label}</Button>
      ) : undefined}
      onMouseEnter={hold}
      onMouseLeave={release}
      onFocus={hold}
      onBlur={release}
    />
  );
}
