import { useEffect, useState } from "react";
import { Button, Input, Toggle } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback } from "../hooks/useSettings";
import type { PreferenceKey, SettingsValues } from "../state/types";
import { splitDirLabel } from "../splitDirLabel";
import { SettingRow } from "../components/SettingRow";

export interface DownloadSectionProps {
  values: SettingsValues;
  canPickDirectory: boolean;
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  onUpdate: <K extends PreferenceKey>(key: K, value: SettingsValues[K]) => void;
  onPickDirectory: () => void;
}

const MAX_RATE_KIB = 1_048_576;

export function DownloadSection({
  values,
  canPickDirectory,
  savingKeys,
  feedback,
  onUpdate,
  onPickDirectory,
}: DownloadSectionProps) {
  const t = zhCN.settings.download;
  const directoryLabel = values["download.default_directory"].label;
  const { head: directoryHead, tail: directoryTail } = splitDirLabel(directoryLabel);
  const committedRate = values["transfer.global_rate_limit_kib"];
  const [rateDraft, setRateDraft] = useState(String(committedRate));
  const [rateValidationError, setRateValidationError] = useState<string | null>(null);

  useEffect(() => {
    setRateDraft(String(committedRate));
    setRateValidationError(null);
  }, [committedRate]);

  const handleApplyRate = () => {
    const trimmed = rateDraft.trim();
    if (!/^\d+$/.test(trimmed)) {
      setRateValidationError(t.rateLimitInvalid);
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isSafeInteger(parsed) || parsed < 0 || parsed > MAX_RATE_KIB) {
      setRateValidationError(t.rateLimitInvalid);
      return;
    }
    setRateValidationError(null);
    onUpdate("transfer.global_rate_limit_kib", parsed);
  };

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionSpeed}</h3>
      <SettingRow
        title={t.rateLimitTitle}
        description={t.rateLimitDesc}
        saving={savingKeys["transfer.global_rate_limit_kib"]}
        feedback={
          rateValidationError
            ? { kind: "error", message: rateValidationError }
            : feedback["transfer.global_rate_limit_kib"]
        }
        control={(labelId) => (
          <div className="mp-rate-limit-control">
            <Input
              aria-labelledby={labelId}
              className="mp-rate-limit-input"
              inputMode="numeric"
              value={rateDraft}
              disabled={Boolean(savingKeys["transfer.global_rate_limit_kib"])}
              onChange={(event) => setRateDraft(event.currentTarget.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") handleApplyRate();
              }}
            />
            <span className="mp-rate-limit-unit">{t.rateLimitUnit}</span>
            <Button
              variant="secondary"
              size="sm"
              disabled={Boolean(savingKeys["transfer.global_rate_limit_kib"])}
              onClick={handleApplyRate}
            >
              {t.rateLimitSave}
            </Button>
          </div>
        )}
      />

      <h3 className="mp-settings-group-title">{t.sectionDirectory}</h3>
      <SettingRow
        title={t.defaultDirTitle}
        description={t.defaultDirDesc}
        saving={savingKeys["download.default_directory"]}
        feedback={feedback["download.default_directory"]}
        control={() => (
          <div className="mp-dir-control">
            {/* head + tail concatenate to the full path, so assistive tech reads it once as plain text. */}
            <span className="mp-dir-label" title={directoryLabel}>
              <span className="mp-dir-head mp-text-truncate" title={directoryHead}>{directoryHead}</span>
              <span className="mp-dir-tail mp-text-truncate" title={directoryTail}>{directoryTail}</span>
            </span>
            {canPickDirectory ? (
              <Button
                variant="secondary"
                size="sm"
                disabled={Boolean(savingKeys["download.default_directory"])}
                onClick={onPickDirectory}
              >
                {t.chooseDir}
              </Button>
            ) : null}
          </div>
        )}
      />
      <SettingRow
        title={t.askBeforeDownloadTitle}
        description={t.askBeforeDownloadDesc}
        saving={savingKeys["transfer.ask_before_download"]}
        feedback={feedback["transfer.ask_before_download"]}
        control={(labelId) => (
          <Toggle
            labelledBy={labelId}
            checked={values["transfer.ask_before_download"]}
            busy={Boolean(savingKeys["transfer.ask_before_download"])}
            onChange={(next) => onUpdate("transfer.ask_before_download", next)}
          />
        )}
      />
    </div>
  );
}
