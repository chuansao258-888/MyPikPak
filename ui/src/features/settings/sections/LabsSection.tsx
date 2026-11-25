import { zhCN } from "../../../locales/zh-CN";
import { SettingRow } from "../components/SettingRow";

export function LabsSection() {
  const t = zhCN.settings.labs;
  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionWebDav}</h3>
      <SettingRow
        title={t.webdavTitle}
        description={t.webdavDesc}
        control={() => (
          <span className="mp-setting-readonly-pill">
            {zhCN.account.webdavDialog.readonlyLabel}
          </span>
        )}
        persistentNotice={{ tone: "info", message: t.webdavReadonlyNote }}
      />
    </div>
  );
}
