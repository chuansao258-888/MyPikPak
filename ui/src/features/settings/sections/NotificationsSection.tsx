import { useRef, useState } from "react";
import { Button, Dialog, InlineNotice, Toggle } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { formatByteSize } from "../../../domain/format";
import type { KeyFeedback } from "../hooks/useSettings";
import type { PreferenceKey, SettingsValues } from "../state/types";
import { SettingRow } from "../components/SettingRow";

export interface NotificationsSectionProps {
  values: SettingsValues;
  notificationPermission: "granted" | "denied" | "unknown";
  cacheBytes: number | null;
  canClearCache: boolean;
  cacheClearing: boolean;
  cacheClearedMsg: string | null;
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  onUpdate: <K extends PreferenceKey>(key: K, value: SettingsValues[K]) => void;
  onClearCache: () => Promise<unknown>;
}

export function NotificationsSection({
  values,
  notificationPermission,
  cacheBytes,
  canClearCache,
  cacheClearing,
  cacheClearedMsg,
  savingKeys,
  feedback,
  onUpdate,
  onClearCache,
}: NotificationsSectionProps) {
  const t = zhCN.settings.notifications;
  const [confirmOpen, setConfirmOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);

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

      {canClearCache ? (
        <>
          <h3 className="mp-settings-group-title">{t.sectionCache}</h3>
          <SettingRow
            title={t.clearCacheTitle}
            description={`${t.clearCacheDesc} ${t.clearCacheSize(
              cacheBytes !== null
                ? formatByteSize(cacheBytes, "file", "", { unit: "MB", fractionDigits: 1 })
                : t.clearCacheCalculating,
            )}`}
            persistentNotice={
              cacheClearedMsg ? { tone: "info", message: cacheClearedMsg } : undefined
            }
            control={() => (
              <Button
                variant="secondary"
                size="sm"
                disabled={cacheClearing}
                onClick={(event) => {
                  triggerRef.current = event.currentTarget;
                  setConfirmOpen(true);
                }}
              >
                {t.clearCacheButton}
              </Button>
            )}
          />
        </>
      ) : null}

      <Dialog
        open={confirmOpen}
        labelledBy="mp-clear-cache-title"
        className="mp-confirm-dialog mp-dialog-panel--alert"
        originElement={triggerRef.current}
        closeDisabled={cacheClearing}
        dismissOnMask={!cacheClearing}
        onClose={() => setConfirmOpen(false)}
      >
        <header className="mp-dialog-header">
          <h2 id="mp-clear-cache-title">{t.clearCacheConfirmTitle}</h2>
        </header>
        <div className="mp-dialog-body">
          <p className="mp-dialog-desc">{t.clearCacheConfirmBody}</p>
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" disabled={cacheClearing} onClick={() => setConfirmOpen(false)}>
            {t.clearCacheCancel}
          </Button>
          <Button
            variant="primary"
            pending={cacheClearing}
            onClick={() => {
              void onClearCache().then(() => setConfirmOpen(false));
            }}
          >
            {t.clearCacheConfirmAction}
          </Button>
        </footer>
      </Dialog>
    </div>
  );
}
