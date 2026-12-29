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

type ConcurrencyKey = "transfer.max_concurrent" | "transfer.max_concurrent_uploads";

function ConcurrencyRow({ settingKey, title, description, max, values, savingKeys, feedback, onUpdate }: TransferSectionProps & {
  settingKey: ConcurrencyKey;
  title: string;
  description: string;
  max: number;
}) {
  const id = useId();
  const options = Array.from({ length: max }, (_, i) => i + 1);
  return (
    <SettingRow title={title} description={description} saving={savingKeys[settingKey]} feedback={feedback[settingKey]}
      control={(labelId) => (
        <div className="mp-settings-select-wrap" aria-labelledby={labelId}>
          <label className="mp-sr-only" htmlFor={id}>{title}</label>
          <Select id={id} value={String(values[settingKey])} onChange={(next) => {
            const number = Number(next);
            if (!savingKeys[settingKey] && options.includes(number)) onUpdate(settingKey, number);
          }}>
            {options.map((number) => <option key={number} value={String(number)}>{zhCN.settings.transfer.maxConcurrentOption(number)}</option>)}
          </Select>
        </div>
      )}
    />
  );
}

export function TransferSection(props: TransferSectionProps) {
  const t = zhCN.settings.transfer;
  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionQueue}</h3>
      <ConcurrencyRow {...props} settingKey="transfer.max_concurrent_uploads" title={t.maxConcurrentUploadsTitle} description={t.maxConcurrentUploadsDesc} max={10} />
      <ConcurrencyRow {...props} settingKey="transfer.max_concurrent" title={t.maxConcurrentTitle} description={t.maxConcurrentDesc} max={5} />
    </div>
  );
}
