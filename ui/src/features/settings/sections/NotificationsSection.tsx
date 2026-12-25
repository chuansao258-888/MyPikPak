import { InlineNotice, Toggle } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback } from "../hooks/useSettings";
import type { PreferenceKey, SettingsValues } from "../state/types";
import { SettingRow } from "../components/SettingRow";

export interface NotificationsSectionProps {
  values: SettingsValues;
  notificationPermission: "granted" | "denied" | "unknown";
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  onUpdate: <K extends PreferenceKey>(key: K, value: SettingsValues[K]) => void;
}

export function NotificationsSection({
  values,
  notificationPermission,
  savingKeys,
  feedback,
  onUpdate,
}: NotificationsSectionProps) {
  const t = zhCN.settings.notifications;

  const deniedNotice =
    notificationPermission === "denied"
      ? { tone: "warning" as const, message: t.permissionDenied }
      : undefined;

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionAlerts}</h3>
      {deniedNotice ? (
        <div className="mp-settings-top-notice">
          <InlineNotice tone={deniedNotice.tone} message={deniedNotice.message} />
        </div>
      ) : null}
      <SettingRow
        title={t.taskCompletedTitle}
        description={t.taskCompletedDesc}
        saving={savingKeys["notifications.task_completed"]}
        feedback={feedback["notifications.task_completed"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["notifications.task_completed"]}
            busy={Boolean(savingKeys["notifications.task_completed"])}
            onChange={(next) => onUpdate("notifications.task_completed", next)}
          />
        )}
      />
      <SettingRow
        title={t.taskFailedTitle}
        description={t.taskFailedDesc}
        saving={savingKeys["notifications.task_failed"]}
        feedback={feedback["notifications.task_failed"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["notifications.task_failed"]}
            busy={Boolean(savingKeys["notifications.task_failed"])}
            onChange={(next) => onUpdate("notifications.task_failed", next)}
          />
        )}
      />
    </div>
  );
}
