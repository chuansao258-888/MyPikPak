import type { ReactNode } from "react";
import { Icon } from "./Icon";
import "./feedback/feedback.css";

export type InlineNoticeTone = "info" | "warning" | "error" | "success";

export interface InlineNoticeProps {
  tone?: InlineNoticeTone;
  message: string;
  action?: ReactNode;
}

export function InlineNotice({ tone = "info", message, action }: InlineNoticeProps) {
  const iconColor =
    tone === "error"
      ? "var(--color-danger)"
      : tone === "warning"
        ? "var(--color-warning)"
        : tone === "success"
          ? "var(--color-success)"
          : "var(--color-accent-link)";

  return (
    <div
      className={`mp-inline-notice mp-inline-notice--${tone}`}
      role={tone === "error" ? "alert" : "status"}
    >
      <div className="mp-inline-notice-body">
        <span style={{ color: iconColor, display: "inline-flex" }}>
          <Icon name={tone === "success" ? "check" : "alert"} size={18} />
        </span>
        <span>{message}</span>
      </div>
      {action ? <div>{action}</div> : null}
    </div>
  );
}
