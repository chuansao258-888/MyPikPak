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
  className?: string;
}

export function InlineNotice({ tone = "info", message, action, onDismiss, dismissLabel, fullWidth = false, className = "" }: InlineNoticeProps) {
  return (
    <NoticeCard
      tone={tone}
      message={message}
      action={action}
      onDismiss={onDismiss}
      dismissLabel={dismissLabel}
      fullWidth={fullWidth}
      className={`mp-inline-notice mp-inline-notice--${tone}${className ? ` ${className}` : ""}`}
    />
  );
}
