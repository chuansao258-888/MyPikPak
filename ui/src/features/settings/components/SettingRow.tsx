import { useId, type ReactNode } from "react";
import { InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback } from "../hooks/useSettings";

export interface SettingRowProps {
  title: string;
  description?: string;
  saving?: boolean;
  feedback?: KeyFeedback;
  persistentNotice?: { tone: "info" | "warning" | "error"; message: string };
  control: (labelId: string) => ReactNode;
}

export function SettingRow({
  title,
  description,
  saving = false,
  feedback,
  persistentNotice,
  control,
}: SettingRowProps) {
  const labelId = useId();
  const showInlineStatus = saving || feedback?.kind === "saved" || feedback?.kind === "error" || feedback?.kind === "runtime_failed";
  const rowNotice =
    persistentNotice ??
    (feedback?.kind === "os_denied" || feedback?.kind === "requires_restart"
      ? { tone: "warning" as const, message: feedback.message }
      : undefined);

  return (
    <div className="mp-setting-row">
      <div className="mp-setting-row-main">
        <div className="mp-setting-row-text">
          <div className="mp-setting-row-title-line">
            <span id={labelId} className="mp-setting-row-title">{title}</span>
            {saving ? (
              <span className="mp-setting-status mp-setting-status--saving" role="status">
                {zhCN.settings.saving}
              </span>
            ) : showInlineStatus && feedback ? (
              feedback.kind === "saved" ? (
                <span className="mp-setting-status mp-setting-status--saved" role="status">
                  {feedback.message}
                </span>
              ) : (
                <InlineNotice size="sm" className="mp-setting-notice mp-setting-status--error" tone="error" message={feedback.message} />
              )
            ) : null}
          </div>
          {description ? <p className="mp-setting-row-desc">{description}</p> : null}
        </div>
        <div className="mp-setting-row-control">{control(labelId)}</div>
      </div>
      {rowNotice ? (
        <div className="mp-setting-row-notice">
          <InlineNotice tone={rowNotice.tone} message={rowNotice.message} />
        </div>
      ) : null}
    </div>
  );
}
