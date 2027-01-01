import { useId } from "react";
import { Radio, Toggle } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback } from "../hooks/useSettings";
import type { PreferenceKey, SettingsValues } from "../state/types";
import { SettingRow } from "../components/SettingRow";

export interface BasicSectionProps {
  values: SettingsValues;
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  orderSettingGlobal?: boolean;
  viewSettingGlobal?: boolean;
  onToggleOrderGlobal?: () => void;
  onToggleViewGlobal?: () => void;
  onUpdate: <K extends PreferenceKey>(key: K, value: SettingsValues[K]) => void;
}

export function BasicSection({
  values,
  savingKeys,
  feedback,
  orderSettingGlobal = false,
  viewSettingGlobal = false,
  onToggleOrderGlobal,
  onToggleViewGlobal,
  onUpdate,
}: BasicSectionProps) {
  const t = zhCN.settings.basic;
  const orderRadioName = useId();
  const viewRadioName = useId();
  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionGeneral}</h3>
      <SettingRow
        title={t.launchAtLoginTitle}
        description={t.launchAtLoginDesc}
        saving={savingKeys["desktop.launch_at_login"]}
        feedback={feedback["desktop.launch_at_login"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["desktop.launch_at_login"]}
            busy={Boolean(savingKeys["desktop.launch_at_login"])}
            onChange={(next) => onUpdate("desktop.launch_at_login", next)}
          />
        )}
      />
      <SettingRow
        title={t.preventSleepTitle}
        description={t.preventSleepDesc}
        saving={savingKeys["general.prevent_sleep"]}
        feedback={feedback["general.prevent_sleep"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["general.prevent_sleep"]}
            busy={Boolean(savingKeys["general.prevent_sleep"])}
            onChange={(next) => onUpdate("general.prevent_sleep", next)}
          />
        )}
      />
      <SettingRow
        title={t.clipboardMagnetTitle}
        description={t.clipboardMagnetDesc}
        saving={savingKeys["general.clipboard_magnet"]}
        feedback={feedback["general.clipboard_magnet"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["general.clipboard_magnet"]}
            busy={Boolean(savingKeys["general.clipboard_magnet"])}
            onChange={(next) => onUpdate("general.clipboard_magnet", next)}
          />
        )}
      />
      <SettingRow
        title={t.linkPreviewTitle}
        description={t.linkPreviewDesc}
        saving={savingKeys["general.link_preview"]}
        feedback={feedback["general.link_preview"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["general.link_preview"]}
            busy={Boolean(savingKeys["general.link_preview"])}
            onChange={(next) => onUpdate("general.link_preview", next)}
          />
        )}
      />
      <SettingRow
        title={t.magnetProtocolTitle}
        description={t.magnetProtocolDesc}
        saving={savingKeys["desktop.magnet_protocol"]}
        feedback={feedback["desktop.magnet_protocol"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["desktop.magnet_protocol"]}
            busy={Boolean(savingKeys["desktop.magnet_protocol"])}
            onChange={(next) => onUpdate("desktop.magnet_protocol", next)}
          />
        )}
      />
      <SettingRow
        title={t.clipboardShareTitle}
        description={t.clipboardShareDesc}
        saving={savingKeys["general.clipboard_share"]}
        feedback={feedback["general.clipboard_share"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["general.clipboard_share"]}
            busy={Boolean(savingKeys["general.clipboard_share"])}
            onChange={(next) => onUpdate("general.clipboard_share", next)}
          />
        )}
      />
      {values.cliEnabled !== undefined ? (
        <SettingRow
          title={t.cliTitle}
          description={t.cliDesc}
          saving={savingKeys.cliEnabled}
          feedback={feedback.cliEnabled}
          control={(labelId) => (
            <Toggle
              labelledBy={labelId}
              checked={Boolean(values.cliEnabled)}
              busy={Boolean(savingKeys.cliEnabled)}
              onChange={(next) => onUpdate("cliEnabled", next)}
            />
          )}
        />
      ) : null}

      <h3 className="mp-settings-group-title">{t.sectionRendering}</h3>
      <SettingRow
        title={t.gpuAccelerationTitle}
        description={t.gpuAccelerationDesc}
        saving={savingKeys["desktop.gpu_acceleration"]}
        feedback={feedback["desktop.gpu_acceleration"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["desktop.gpu_acceleration"]}
            busy={Boolean(savingKeys["desktop.gpu_acceleration"])}
            onChange={(next) => onUpdate("desktop.gpu_acceleration", next)}
          />
        )}
      />
      <SettingRow
        title={t.compatRenderingTitle}
        description={t.compatRenderingDesc}
        saving={savingKeys["desktop.compat_rendering"]}
        feedback={feedback["desktop.compat_rendering"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["desktop.compat_rendering"]}
            busy={Boolean(savingKeys["desktop.compat_rendering"])}
            onChange={(next) => onUpdate("desktop.compat_rendering", next)}
          />
        )}
      />

      <h3 className="mp-settings-group-title">{t.orderPreferTitle}</h3>
      <div className="mp-radio-group" role="radiogroup" aria-label={t.orderPreferTitle}>
        <Radio
          name={orderRadioName}
          label={t.orderPreferFolder}
          checked={!orderSettingGlobal}
          onChange={() => {
            if (orderSettingGlobal) onToggleOrderGlobal?.();
          }}
        />
        <Radio
          name={orderRadioName}
          label={t.orderPreferGlobal}
          checked={orderSettingGlobal}
          onChange={() => {
            if (!orderSettingGlobal) onToggleOrderGlobal?.();
          }}
        />
      </div>

      <h3 className="mp-settings-group-title">{t.viewPreferTitle}</h3>
      <div className="mp-radio-group" role="radiogroup" aria-label={t.viewPreferTitle}>
        <Radio
          name={viewRadioName}
          label={t.viewPreferFolder}
          checked={!viewSettingGlobal}
          onChange={() => {
            if (viewSettingGlobal) onToggleViewGlobal?.();
          }}
        />
        <Radio
          name={viewRadioName}
          label={t.viewPreferGlobal}
          checked={viewSettingGlobal}
          onChange={() => {
            if (!viewSettingGlobal) onToggleViewGlobal?.();
          }}
        />
      </div>
    </div>
  );
}
