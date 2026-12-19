import type { HTMLAttributes, ReactNode, Ref } from "react";
import { Icon, type IconName } from "./Icon";

export type NoticeCardTone = "info" | "warning" | "error" | "success";

export interface NoticeCardProps extends Omit<HTMLAttributes<HTMLDivElement>, "children" | "role"> {
  tone?: NoticeCardTone;
  message: ReactNode;
  icon?: IconName | null;
  action?: ReactNode;
  onDismiss?: () => void;
  dismissLabel?: string;
  /** Dialog-form stacks may stretch the card to the form width; page-level cards stay fit-content. */
  fullWidth?: boolean;
  role?: "status" | "alert";
  ref?: Ref<HTMLDivElement>;
}

const TONE_ICON: Record<NoticeCardTone, IconName> = {
  info: "info",
  warning: "alert",
  error: "alert",
  success: "check",
};

/** FB-21 option A (user 2026-12-19): the single visual surface shared by T2 Toast and T3 InlineNotice. */
// reuse-ignore: UIF R17/NoticeCard entry point (FB-21), consumed by Toast and InlineNotice
export function NoticeCard({
  tone = "info",
  message,
  icon,
  action,
  onDismiss,
  dismissLabel,
  fullWidth = false,
  role,
  className = "",
  ref,
  ...rest
}: NoticeCardProps) {
  const classes = [
    "mp-notice-card",
    `mp-notice-card--${tone}`,
    fullWidth ? "mp-notice-card--full" : "",
    className,
  ].filter(Boolean).join(" ");
  return (
    <div ref={ref} className={classes} role={role ?? (tone === "error" ? "alert" : "status")} {...rest}>
      {icon !== null && <span className={`mp-notice-icon mp-notice-icon--${tone}`} aria-hidden="true">
        <Icon name={icon ?? TONE_ICON[tone]} size={16} />
      </span>}
      <div className="mp-notice-card-text">{message}</div>
      {action ? <div className="mp-notice-card-action">{action}</div> : null}
      {onDismiss ? (
        <button type="button" className="mp-notice-close" aria-label={dismissLabel} onClick={onDismiss}>
          <Icon name="x" size={16} />
        </button>
      ) : null}
    </div>
  );
}
