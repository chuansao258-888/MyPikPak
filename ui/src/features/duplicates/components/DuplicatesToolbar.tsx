import { useId } from "react";
import { SegmentedControl, Select } from "../../../components";
import type { DuplicateScope, KeepStrategy } from "../../../domain/duplicates";
import { zhCN } from "../../../locales/zh-CN";
import { MIN_SIZE_OPTIONS, STRATEGY_OPTIONS } from "./duplicatesFilterOptions";

const t = zhCN.duplicates;

export function DuplicatesToolbar({
  scope,
  folderScope,
  onScope,
  minSize,
  onMinSize,
  strategy,
  onStrategy,
  compact = false,
}: {
  scope: DuplicateScope;
  folderScope: DuplicateScope | null;
  onScope: (scope: DuplicateScope) => void;
  minSize: number;
  onMinSize: (value: number) => void;
  strategy: KeepStrategy;
  onStrategy: (value: KeepStrategy) => void;
  compact?: boolean;
}) {
  const minSizeId = useId();
  const strategyId = useId();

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
          <div className="mp-duplicates-select-field">
            <label htmlFor={strategyId}>{t.strategyLabel}</label>
            <Select id={strategyId} size="sm" value={strategy} onChange={(val) => onStrategy(val as KeepStrategy)}>
              {STRATEGY_OPTIONS.map((option) => (
                <option key={option.value} value={option.value}>{option.label}</option>
              ))}
            </Select>
          </div>
        </div>
      )}
    </div>
  );
}
