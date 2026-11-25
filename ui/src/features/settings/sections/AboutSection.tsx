import { Button, InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { UpdateCheckResult } from "../state/types";
import { SettingRow } from "../components/SettingRow";

export interface AboutSectionProps {
  appVersion: string;
  buildChannel: string;
  canCheckUpdate: boolean;
  checkingUpdate: boolean;
  updateResult: UpdateCheckResult | null;
  onCheckUpdate: () => void;
}

export function AboutSection({
  appVersion,
  buildChannel,
  canCheckUpdate,
  checkingUpdate,
  updateResult,
  onCheckUpdate,
}: AboutSectionProps) {
  const t = zhCN.settings.about;
  const showButton = canCheckUpdate && updateResult?.status !== "unavailable";

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionVersion}</h3>
      <SettingRow
        title={t.appName}
        description={`${t.versionLabel}：${appVersion} · ${t.channelLabel}：${buildChannel}`}
        control={() =>
          showButton ? (
            <Button variant="secondary" size="sm" disabled={checkingUpdate} onClick={onCheckUpdate}>
              {checkingUpdate ? t.checkingUpdate : t.checkUpdate}
            </Button>
          ) : null
        }
      />
      {updateResult && updateResult.status !== "unavailable" ? (
        <div className="mp-settings-top-notice">
          <InlineNotice
            tone={updateResult.status === "error" ? "error" : "info"}
            message={
              updateResult.status === "up_to_date"
                ? t.upToDate(updateResult.currentVersion)
                : updateResult.status === "update_available"
                  ? t.updateAvailable(updateResult.latestVersion)
                  : t.updateError
            }
          />
        </div>
      ) : null}
    </div>
  );
}
