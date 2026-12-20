import type { ReactNode } from "react";
import { NoticeCard, type NoticeCardTone } from "./NoticeCard";
import "./feedback/feedback.css";

export type InlineNoticeTone = NoticeCardTone;

export interface InlineNoticeProps {
  tone?: InlineNoticeTone;
  message: string;
  action?: ReactNode;
  onDismiss?: () => void;
  dismissLabel?: string;
  fullWidth?: boolean;
  /** "sm" = 12 px text for a notice that sits inside a row or a form line. */
  size?: "md" | "sm";
  className?: string;
}

export function InlineNotice({ tone = "info", message, action, onDismiss, dismissLabel, fullWidth = false, size = "md", className = "" }: InlineNoticeProps) {
  return (
    <NoticeCard
      tone={tone}
      message={message}
      action={action}
      onDismiss={onDismiss}
      dismissLabel={dismissLabel}
      fullWidth={fullWidth}
      className={`mp-inline-notice mp-inline-notice--${tone}${size === "sm" ? " mp-inline-notice--sm" : ""}${className ? ` ${className}` : ""}`}
    />
  );
}
