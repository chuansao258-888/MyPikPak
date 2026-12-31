import { useEffect, useRef, useState } from "react";
import { Button, Input, Toggle } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback } from "../hooks/useSettings";
import type { PreferenceKey, SettingsValues, SubtitleAiStorage } from "../state/types";
import { splitDirLabel } from "../splitDirLabel";
import { SettingRow } from "../components/SettingRow";

export interface DownloadSectionProps {
  values: SettingsValues;
  canPickDirectory: boolean;
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  onUpdate: <K extends PreferenceKey>(key: K, value: SettingsValues[K]) => void;
  onPickDirectory: () => void;
  subtitleAi?: SubtitleAiStorage | null;
  /** SAI-R13: opens the confirmation; `origin` gets the focus back. */
  onDeleteSubtitleAi?: (origin: HTMLElement) => void;
}

const RATE_KEY = "transfer.global_rate_limit_kib";
const MAX_RATE_KIB = 1_048_576;

export function DownloadSection({
  values,
  canPickDirectory,
  savingKeys,
  feedback,
  onUpdate,
  onPickDirectory,
  subtitleAi,
  onDeleteSubtitleAi,
}: DownloadSectionProps) {
  const t = zhCN.settings.download;
  const directoryLabel = values["download.default_directory"].label;
  const { head: directoryHead, tail: directoryTail } = splitDirLabel(directoryLabel);
  const committedRate = values[RATE_KEY];
  const savingRate = Boolean(savingKeys[RATE_KEY]);
  const [rateDraft, setRateDraft] = useState(String(committedRate));
  const [rateValidationError, setRateValidationError] = useState<string | null>(null);

  const shownRate = useRef(committedRate);
  /** Confirmed while another rate was being saved; it is sent once that save has its answer. */
  const waitingRate = useRef<number | null>(null);

  // The rate changed from outside or was rolled back: a field the user has edited since keeps its text.
  useEffect(() => {
    const before = String(shownRate.current);
    shownRate.current = committedRate;
    setRateDraft((draft) => (draft === before ? String(committedRate) : draft));
    setRateValidationError(null);
  }, [committedRate]);

  useEffect(() => {
    const next = waitingRate.current;
    if (savingRate || next === null) return;
    waitingRate.current = null;
    onUpdate(RATE_KEY, next);
  }, [savingRate, onUpdate]);

  // LC-37: the controls stay enabled while a value is saved, so the focus stays.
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
    setRateDraft(String(parsed));
    if (!savingRate) onUpdate(RATE_KEY, parsed);
    // During a save `committedRate` is the rate that is on its way.
    else waitingRate.current = parsed === committedRate ? null : parsed;
  };

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionSpeed}</h3>
      <SettingRow
        title={t.rateLimitTitle}
        description={t.rateLimitDesc}
        saving={savingRate}
        feedback={
          rateValidationError
            ? { kind: "error", message: rateValidationError }
            : feedback[RATE_KEY]
        }
        control={(labelId) => (
          <div className="mp-rate-limit-control">
            <Input
              aria-labelledby={labelId}
              className="mp-rate-limit-input"
              inputMode="numeric"
              value={rateDraft}
              onChange={(event) => setRateDraft(event.currentTarget.value)}
              onKeyDown={(event) => {
                if (event.key !== "Enter") return;
                event.preventDefault();
                handleApplyRate();
              }}
            />
            <span className="mp-rate-limit-unit">{t.rateLimitUnit}</span>
            <Button
              variant="secondary"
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
                onClick={() => { if (!savingKeys["download.default_directory"]) onPickDirectory(); }}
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
      {subtitleAi && subtitleAi.installedBytes > 0 ? (
        <SettingRow
          title={t.subtitleAiTitle}
          description={t.subtitleAiDesc(formatByteSize(subtitleAi.installedBytes, "file", "", { compact: true }))}
          control={() => {
            const { head, tail } = splitDirLabel(subtitleAi.folder);
            return (
              <div className="mp-dir-control">
                <span className="mp-dir-label" title={subtitleAi.folder}>
                  <span className="mp-dir-head mp-text-truncate" title={head}>{head}</span>
                  <span className="mp-dir-tail mp-text-truncate" title={tail}>{tail}</span>
                </span>
                <Button variant="secondary" size="sm" onClick={(event) => onDeleteSubtitleAi?.(event.currentTarget)}>
                  {t.subtitleAiDelete}
                </Button>
              </div>
            );
          }}
        />
      ) : null}
    </div>
  );
}
