import { useId } from "react";
import { Button, SegmentedControl, Select } from "../../../components";
import type { DuplicateScope } from "../../../domain/duplicates";
import { zhCN } from "../../../locales/zh-CN";
import { MIN_SIZE_OPTIONS } from "./duplicatesFilterOptions";

const t = zhCN.duplicates;

export function DuplicatesToolbar({
  scope,
  folderScope,
  onScope,
  minSize,
  onMinSize,
  ruleCount,
  rulesLoading,
  onEditRules,
  compact = false,
}: {
  scope: DuplicateScope;
  folderScope: DuplicateScope | null;
  onScope: (scope: DuplicateScope) => void;
  minSize: number;
  onMinSize: (value: number) => void;
  ruleCount: number;
  rulesLoading: boolean;
  onEditRules: () => void;
  compact?: boolean;
}) {
  const minSizeId = useId();

  return (
    <div className="mp-duplicates-controls" aria-label={t.filterAriaLabel}>
      {folderScope ? (
        <SegmentedControl
          className="mp-lit"
          ariaLabel={t.scopeLabel}
          value={scope.kind === "folder" ? "folder" : "all"}
          onChange={(next) => onScope(next === "folder" ? folderScope : { kind: "all" })}
          options={[
            { value: "folder", label: t.currentFolder },
            { value: "all", label: t.scopeAll },
          ]}
        />
      ) : null}
      {compact ? null : (
        <div className="mp-duplicates-selects">
          <div className="mp-duplicates-select-field">
            <label htmlFor={minSizeId}>{t.minSizeLabel}</label>
            <Select id={minSizeId} size="sm" value={String(minSize)} onChange={(val) => onMinSize(Number(val))}>
              {MIN_SIZE_OPTIONS.map((option) => (
                <option key={option.value} value={String(option.value)}>{option.label}</option>
              ))}
            </Select>
          </div>
          <div className="mp-duplicates-rule-field">
            <span>{t.keepRulesLabel}</span>
            <Button
              variant="secondary"
              size="sm"
              aria-haspopup="dialog"
              disabled={rulesLoading}
              onClick={onEditRules}
            >
              {t.keepRulesCount(ruleCount)}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
