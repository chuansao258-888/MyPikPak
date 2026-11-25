import { useId } from "react";
import { Select } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback } from "../hooks/useSettings";
import type { PreferenceKey, SettingsValues } from "../state/types";
import { SettingRow } from "../components/SettingRow";

export interface TransferSectionProps {
  values: SettingsValues;
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  onUpdate: <K extends PreferenceKey>(key: K, value: SettingsValues[K]) => void;
}

const CONCURRENT_OPTIONS = [1, 2, 3, 5] as const;

export function TransferSection({ values, savingKeys, feedback, onUpdate }: TransferSectionProps) {
  const t = zhCN.settings.transfer;
  const selectId = useId();
  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionQueue}</h3>
      <SettingRow
        title={t.maxConcurrentTitle}
        description={t.maxConcurrentDesc}
        saving={savingKeys["transfer.max_concurrent"]}
        feedback={feedback["transfer.max_concurrent"]}
        control={(labelId) => (
          <div className="mp-settings-select-wrap" aria-labelledby={labelId}>
            <label className="mp-sr-only" htmlFor={selectId}>{t.maxConcurrentTitle}</label>
            <Select
              id={selectId}
              value={String(values["transfer.max_concurrent"])}
              onChange={(next) => {
                if (savingKeys["transfer.max_concurrent"]) return;
                const num = Number(next);
                if (CONCURRENT_OPTIONS.includes(num as 1 | 2 | 3 | 5)) {
                  onUpdate("transfer.max_concurrent", num);
                }
              }}
            >
              {CONCURRENT_OPTIONS.map((n) => (
                <option key={n} value={String(n)}>
                  {t.maxConcurrentOption(n)}
                </option>
              ))}
            </Select>
          </div>
        )}
      />
    </div>
  );
}
